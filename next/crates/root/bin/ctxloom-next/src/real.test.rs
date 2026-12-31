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
    let spawner = runner_spawner(places.clone(), fs, program, env);
    let worker = WorkerName::from("brisk-copper-moth");
    let args = ["runner", "brisk-copper-moth", "brisk-copper-moth.1"].map(String::from);
    let spawned = spawner.spawn_with(&worker, &args).expect("started");
    tokio::task::spawn_blocking(move || {
        let _ = spawned.wait();
    })
    .await
    .expect("waited");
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

#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "a test writes a settings file and a library to its own directory"
)]
fn the_setting_library_dir_decides_where_the_home_layer_is_read_and_is_recorded_on_the_role() {
    let dir = TestDir::new("real-library-dir");
    let data = dir.path().join("data");
    let project = dir.path().join("project");
    let elsewhere = dir.path().join("elsewhere");
    let app = project.join(".ctxloom");
    std::fs::create_dir_all(&data).expect("a data directory");
    std::fs::create_dir_all(app.join("content/bundles/v2/project/profiles")).expect("a bundle");
    std::fs::create_dir_all(app.join("content/bundles/v2/project/fragments")).expect("a bundle");
    std::fs::create_dir_all(elsewhere.join("library")).expect("a home layer");
    std::fs::write(app.join("config.yaml"), "schema_version: 10\n").expect("config");
    std::fs::write(
        app.join("content/bundles/v2/project/bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    )
    .expect("bundle");
    std::fs::write(
        app.join("content/bundles/v2/project/profiles/writing.yaml"),
        "bundles: [project]\n",
    )
    .expect("profile");
    std::fs::write(
        app.join("content/bundles/v2/project/fragments/tone.md"),
        "TONE\n",
    )
    .expect("fragment");
    // A role that only the home layer named by the setting has.
    std::fs::write(
        elsewhere.join("library/config.yaml"),
        "schema_version: 10\nagents:\n  homey:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        model: haiku\n        permissions:\n          defaultMode: acceptEdits\n",
    )
    .expect("home config");
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("fs"));
    let env = EnvSnapshot::of([("HOME", "/nonexistent")]);
    let config =
        FileConfig::new(Arc::clone(&fs), data.clone()).with_libraries(libraries_of(&fs, &env, ""));
    // Setting not made: `~/.ctxloom` of the account, which has nothing here.
    assert!(matches!(
        config.admit("homey", &project),
        Err(Refusal::NoSuchRole { .. })
    ));
    std::fs::write(
        data.join("config.json"),
        format!("{{\"library.dir\":\"{}\"}}", elsewhere.display()),
    )
    .expect("settings");
    let admitted = config.admit("homey", &project).expect("admitted");
    assert_eq!(admitted.library_home, elsewhere.display().to_string());
    assert!(admitted.guidance.contains("TONE"), "{}", admitted.guidance);
}

/// What her settings leave out of a role is left out by the judge of every start (`admit_working` is what it asks), as by an opening.
#[test]
#[allow(
    clippy::disallowed_methods,
    reason = "a test writes a settings file and a library to its own directory"
)]
fn what_her_settings_leave_out_of_a_role_is_left_out_when_the_judge_asks() {
    let dir = TestDir::new("real-leave-out");
    let data = dir.path().join("data");
    let project = dir.path().join("project");
    let app = project.join(".ctxloom");
    let bundle = app.join("content/bundles/v2/project");
    std::fs::create_dir_all(bundle.join("profiles")).expect("a bundle");
    std::fs::create_dir_all(bundle.join("fragments")).expect("a bundle");
    std::fs::create_dir_all(&data).expect("a data directory");
    std::fs::write(
        app.join("config.yaml"),
        "schema_version: 10\nagents:\n  scribe:\n    engine: claude-code\n    profiles: [writing]\n    runtime: host\n    engines:\n      claude-code:\n        model: haiku\n        permissions:\n          defaultMode: acceptEdits\n",
    )
    .expect("config");
    std::fs::write(
        bundle.join("bundle.yaml"),
        "schema_version: 4\nversion: 1.0.0\n",
    )
    .expect("bundle");
    std::fs::write(bundle.join("profiles/writing.yaml"), "bundles: [project]\n").expect("profile");
    std::fs::write(bundle.join("fragments/tone.md"), "TONE-TEXT\n").expect("fragment");
    std::fs::write(bundle.join("fragments/other.md"), "OTHER-TEXT\n").expect("fragment");
    let fs: Arc<dyn Fs> =
        Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("fs"));
    let env = EnvSnapshot::of([("HOME", "/nonexistent")]);
    let config =
        FileConfig::new(Arc::clone(&fs), data.clone()).with_libraries(libraries_of(&fs, &env, ""));
    let by_the_judge = || {
        config
            .admit_working("scribe", &project, &project, true)
            .expect("admitted")
            .guidance
    };
    let before = by_the_judge();
    assert!(
        before.contains("TONE-TEXT") && before.contains("OTHER-TEXT"),
        "{before}"
    );
    std::fs::write(
        data.join("config.json"),
        r#"{"leave-out.by-role":{"scribe":["project#fragments/tone"]}}"#,
    )
    .expect("settings");
    let after = by_the_judge();
    assert!(
        !after.contains("TONE-TEXT") && after.contains("OTHER-TEXT"),
        "{after}"
    );
}
