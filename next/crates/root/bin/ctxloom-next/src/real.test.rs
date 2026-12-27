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
    // The program writes what it was given to a file of the seat's folder, its working directory.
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
    let seat = SeatName::from("brisk-copper-moth");
    let exited = runners
        .start(&seat, &RunId::from("brisk-copper-moth.1"))
        .expect("started");
    exited.await;
    let given = std::fs::read_to_string(places.seat_dir(&seat).expect("dir").join("given.txt"))
        .expect("what it was given");
    assert_eq!(
        given,
        "test-key-1|||runner brisk-copper-moth brisk-copper-moth.1"
    );
}
