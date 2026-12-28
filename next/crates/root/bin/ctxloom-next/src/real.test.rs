//! A child's login: from the daemon's environment, by the names that Claude's adapter allows, into the runner's environment and
//! nowhere else. The logins here are made up and begin with `test-`.

use std::os::unix::fs::PermissionsExt as _;

use test_dir::TestDir;

use super::*;

#[test]
fn the_names_are_the_ones_claude_allows_for_a_child() {
    assert_eq!(
        credential_names(),
        ["CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_API_KEY"]
    );
}

#[tokio::test]
#[allow(
    clippy::disallowed_methods,
    reason = "a test writes a program to its own directory and reads what it wrote"
)]
async fn a_runner_is_given_the_login_by_its_allowed_names_and_nothing_else_of_the_environment() {
    let dir = TestDir::new("real-runners");
    let data = dir.path().join("data");
    let program = dir.path().join("fake-ctxloom-next");
    // The program writes what it was given to a file of the worker's folder, its working directory.
    std::fs::write(
        &program,
        "#!/bin/sh\nprintf '%s|%s|%s|%s' \"$ANTHROPIC_API_KEY\" \"$CLAUDE_CODE_OAUTH_TOKEN\" \"$SECRET_OF_THE_PERSON\" \"$1 $2 $3\" > given.txt\n",
    )
    .expect("a program");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).expect("executable");
    let places = Places::at(&data).expect("places");
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("fs"));
    let env = EnvSnapshot::of([
        ("PATH", "/usr/bin:/bin"),
        ("HOME", "/nonexistent"),
        ("ANTHROPIC_API_KEY", "test-key-1"),
        ("SECRET_OF_THE_PERSON", "test-not-for-the-runner"),
    ]);
    let runners = RealRunners::new(places.clone(), fs, program, env);
    let worker = WorkerName::from("brisk-copper-moth");
    let exited = runners
        .start(&worker, &RunId::from("brisk-copper-moth.1"))
        .expect("started");
    exited.await;
    let given = std::fs::read_to_string(places.worker_dir(&worker).expect("dir").join("given.txt"))
        .expect("what it was given");
    assert_eq!(
        given,
        "test-key-1|||runner brisk-copper-moth brisk-copper-moth.1"
    );
}

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "a test writes a settings file to its own directory"
)]
fn settings_that_cannot_be_read_make_a_close_keep_whatever_is_ignored() {
    let dir = TestDir::new("real-ignored-rule");
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).expect("a data directory");
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("fs"));
    let config = FileConfig::new(fs, data.clone());
    // No file: ctxloom's own choices, read.
    assert!(!config.ignored_rule().settings_unreadable);
    std::fs::write(data.join("config.json"), "{\"tree.ignored-size\":").expect("a spoiled file");
    assert!(
        config.ignored_rule().settings_unreadable,
        "a file that cannot be read says so, and is not the defaults"
    );
    std::fs::write(data.join("config.json"), "{\"tree.ignored-size\":2048}").expect("a file");
    let rule = config.ignored_rule();
    assert!(!rule.settings_unreadable);
    assert_eq!(rule.max_bytes, 2048);
}
