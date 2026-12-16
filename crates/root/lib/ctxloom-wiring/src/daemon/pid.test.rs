//! Signalling a process by its pid does not depend on the `PATH` the daemon was given: the daemon's
//! environment is its spawner's `PATH` and nothing else, and a `PATH` without `kill` or `ps` left a
//! supervisor unable to kill a wedged server (it said only that the server was still there).
//!
//! Every signal these tests send to a pid that is not their own child is signal 0, which tests
//! delivery and harms nothing: a `-KILL` to a pid `kill` wraps to -1 once ended a whole login session.

use std::process::{Command, Stdio};

use std::path::PathBuf;

use super::{candidates, exited, signal};

fn sleeper() -> std::process::Child {
    Command::new("sleep")
        .arg("60")
        .stdin(Stdio::null())
        .spawn()
        .expect("sleep starts")
}

/// `kill` and `ps` are tried in the standard places before the `PATH` is consulted.
#[test]
fn test_the_standard_places_are_tried_before_the_path() {
    let tried: Vec<PathBuf> = candidates("kill").collect();
    assert_eq!(
        tried,
        ["/usr/bin/kill", "/bin/kill", "kill"]
            .map(PathBuf::from)
            .to_vec()
    );
}

/// A kill reaches the process.
#[test]
fn test_a_process_is_killed() {
    let mut child = sleeper();
    signal("-KILL", child.id()).expect("the kill is sent");
    let status = child.wait().expect("the child ends");
    assert!(!status.success(), "{status:?}");
}

/// A signal that cannot be sent says why. `i32::MAX` is past every kernel's `pid_max`, so no process
/// holds it.
#[test]
fn test_a_signal_says_why_it_could_not_be_sent() {
    let refused = signal("-0", i32::MAX as u32).expect_err("no such process");
    assert!(!refused.is_empty());
}

/// A pid `kill` would read as no single process is refused before `kill` runs: 0 is the caller's own
/// process group, and `u32::MAX` wraps to -1, every process the user may signal.
#[test]
fn test_a_pid_that_names_no_single_process_is_never_signalled() {
    for pid in [0, u32::MAX, i32::MAX as u32 + 1] {
        let refused = signal("-0", pid).expect_err("refused");
        assert!(
            refused.contains("names no single process"),
            "{pid}: {refused}"
        );
    }
}

/// A process that is running has not exited, and one that has gone has.
#[test]
fn test_a_process_is_known_to_have_exited() {
    let mut child = sleeper();
    assert!(!exited(child.id()));
    child.kill().expect("killed");
    child.wait().expect("reaped");
    assert!(exited(child.id()));
}
