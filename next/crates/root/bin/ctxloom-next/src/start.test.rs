//! What waiting for the daemon does when the daemon does not come, with scripted programs as the supervisor (the real one
//! is the integration tests'). None of them waits out its limit but the one that is about the limit.

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use file_system::Fs;
use test_dir::TestDir;
use worker_host::Places;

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

/// The value `read` gives once it gives one: what another process is still writing is waited for, never read half-written.
fn eventually<T>(read: impl Fn() -> Option<T>) -> T {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(value) = read() {
            return value;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the other process never wrote it"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A supervisor started is in a session of its own, and its output is in the log, not on this process's streams.
#[tokio::test]
async fn the_supervisor_is_in_a_session_of_its_own_with_its_output_in_a_file() {
    let (dir, places) = home("start-detached");
    let mine = dir.path().join("session");
    let body = format!(
        // The file exists and is empty for a second, as it is for the moment of any slow `ps`: the race is forced.
        ": > {0} ; sleep 1 ; ps -o sid= -p $$ > {0} ; echo said-in-the-log; exit 0",
        mine.display()
    );
    let _ = ensure(
        fs().as_ref(),
        &places,
        script(&body),
        Duration::from_millis(300),
    )
    .await;
    // `ensure` returns when its wait ends, not when the script has written: the file is created (empty) by the shell before `ps` has
    // said anything, so it is read when it holds a number, and the log when it holds the line.
    let sid: u32 = eventually(|| fs().read_to_string(&mine).ok()?.trim().parse().ok());
    eventually(|| {
        (fs().read_to_string(&places.supervisor_log()).ok()? == "said-in-the-log\n").then_some(())
    });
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

/// The supervisor is nobody's descendant: a stop of the command that started it (or of the agent whose command it was) ends the
/// process tree of that command, and the daemon must not be in it.
#[tokio::test]
async fn a_supervisor_is_not_a_child_of_the_command_that_started_it() {
    let (dir, places) = home("start-orphan");
    let seen = dir.path().join("parent");
    let _ = ensure(
        fs().as_ref(),
        &places,
        script(&format!("echo $PPID > {}", seen.display())),
        Duration::from_secs(1),
    )
    .await;
    let parent: u32 = fs().read_to_string(&seen).unwrap().trim().parse().unwrap();
    assert_ne!(parent, std::process::id(), "a child of the command");
}

/// Its end is heard all the same: the status of a supervisor that is not the command's child is told by the process between.
#[tokio::test]
async fn the_status_of_a_supervisor_that_is_not_a_child_is_heard() {
    let (_dir, places) = home("start-orphan-status");
    let err = ensure(
        fs().as_ref(),
        &places,
        script("exit 7"),
        Duration::from_secs(60),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code(), "ctxloom-next-supervisor-ended", "{err}");
    assert!(err.to_string().contains('7') || crate::messages::say(&*err).contains('7'));
}

/// A supervisor that lives is not waited for by the start itself: the limit ends the wait, not the supervisor's end.
#[tokio::test]
async fn a_supervisor_that_lives_does_not_hold_the_start() {
    let (_dir, places) = home("start-lives");
    let started = Instant::now();
    let err = ensure(
        fs().as_ref(),
        &places,
        script("exec sleep 8"),
        Duration::from_secs(1),
    )
    .await
    .unwrap_err();
    assert_eq!(err.code(), "ctxloom-next-daemon-not-serving", "{err}");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
}
