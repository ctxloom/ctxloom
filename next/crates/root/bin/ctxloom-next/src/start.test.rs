//! What waiting for the daemon does when the daemon does not come, with scripted programs as the supervisor (the real one
//! is the integration tests'). None of them waits out its limit but the one that is about the limit.

use std::sync::Arc;
use std::time::{Duration, Instant};

use coded_diagnostic::Diagnostic as _;
use file_system::Fs;
use seat_host::Places;
use test_dir::TestDir;

use super::*;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

fn script(body: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command.arg("-c").arg(body);
    command
}

fn home(name: &str) -> (TestDir, Places) {
    let dir = TestDir::new(name);
    let places = Places::at(dir.path().join("data")).unwrap();
    (dir, places)
}

/// A supervisor that ends in failure before any daemon serves ends the wait at once, and the error names its log and what
/// it said there.
#[tokio::test]
async fn a_supervisor_that_fails_ends_the_wait_and_the_error_names_its_log() {
    let (_dir, places) = home("start-fails");
    let started = Instant::now();
    let err = ensure(
        fs().as_ref(),
        &places,
        script("echo 'it cannot be kept'; exit 3"),
        Duration::from_secs(120),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code(), "ctxloom-next-supervisor-ended", "{err}");
    let said = crate::messages::say(&*err);
    assert!(
        said.contains(&places.supervisor_log().display().to_string()),
        "{said}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(60),
        "it waited out its limit"
    );
    let log = fs().read_to_string(&places.supervisor_log()).unwrap();
    assert_eq!(log, "it cannot be kept\n");
}

/// A supervisor that cannot be started at all is named, with its log.
#[tokio::test]
async fn a_supervisor_that_cannot_be_started_is_named() {
    let (_dir, places) = home("start-missing");
    let err = ensure(
        fs().as_ref(),
        &places,
        Command::new("/nonexistent/ctxloom-next"),
        Duration::from_secs(120),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code(), "ctxloom-next-cannot-start-supervisor", "{err}");
    let said = crate::messages::say(&*err);
    assert!(said.contains("/nonexistent/ctxloom-next"), "{said}");
    assert!(said.contains("supervisor.log"), "{said}");
}

/// A supervisor that ended well (another keeps the home) is not an error, and the wait goes on until the limit, when the
/// error says how long it was and names the log.
#[tokio::test]
async fn a_daemon_that_does_not_come_is_given_the_time_and_then_named() {
    let (_dir, places) = home("start-limit");
    let err = ensure(
        fs().as_ref(),
        &places,
        script("exit 0"),
        Duration::from_millis(300),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code(), "ctxloom-next-daemon-not-serving", "{err}");
    let said = crate::messages::say(&*err);
    assert!(said.contains("supervisor.log"), "{said}");
}

/// A supervisor started is in a session of its own, and its output is in the log, not on this process's streams.
#[tokio::test]
async fn the_supervisor_is_in_a_session_of_its_own_with_its_output_in_a_file() {
    let (dir, places) = home("start-detached");
    let mine = dir.path().join("session");
    let body = format!(
        "ps -o sid= -p $$ > {} ; echo said-in-the-log; exit 0",
        mine.display()
    );
    let _ = ensure(
        fs().as_ref(),
        &places,
        script(&body),
        Duration::from_millis(300),
    )
    .await;
    let sid: u32 = fs().read_to_string(&mine).unwrap().trim().parse().unwrap();
    let own = std::process::id();
    let session_of = |pid: u32| {
        let stat = fs()
            .read_to_string(Path::new(&format!("/proc/{pid}/stat")))
            .unwrap();
        stat[stat.rfind(')').unwrap() + 1..]
            .split_whitespace()
            .nth(3)
            .unwrap()
            .parse::<u32>()
            .unwrap()
    };
    assert_ne!(sid, session_of(own), "it shares our session");
    assert_eq!(
        fs().read_to_string(&places.supervisor_log()).unwrap(),
        "said-in-the-log\n"
    );
}
