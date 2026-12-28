//! What a runner makes of the versions its daemon speaks: when it is to end its run, and when not.

use std::time::Duration;

use super::*;

fn at(seconds: u64) -> At {
    At::from_unix(Duration::from_secs(seconds))
}

const OTHER: u32 = runner_wire::PROTOCOL + 1;

/// A daemon that speaks the runner's protocol sets no end.
#[test]
fn a_daemon_that_speaks_the_same_protocol_sets_no_deadline() {
    let upgrade = Upgrade::new(Duration::from_secs(600));
    assert!(!upgrade.learned(runner_wire::PROTOCOL, at(100)));
    assert_eq!(upgrade.deadline(), None);
}

/// The time to finish is counted from the moment the runner learned, by its own clock.
#[test]
fn the_deadline_is_the_moment_learned_and_the_time_given() {
    let upgrade = Upgrade::new(Duration::from_secs(600));
    assert!(
        upgrade.learned(OTHER, at(100)),
        "the first time makes the end due"
    );
    assert_eq!(upgrade.deadline(), Some(at(700)));
}

/// A daemon replaced twice does not give the turn more time than it was given: the first moment stands.
#[test]
fn a_second_daemon_of_another_version_does_not_move_the_deadline() {
    let upgrade = Upgrade::new(Duration::from_secs(600));
    upgrade.learned(OTHER, at(100));
    assert!(!upgrade.learned(OTHER + 1, at(400)));
    assert_eq!(upgrade.deadline(), Some(at(700)));
}

/// A daemon that speaks the runner's protocol again before the end takes the end back, and a later other one starts it anew.
#[test]
fn a_daemon_that_is_compatible_again_takes_the_deadline_back() {
    let upgrade = Upgrade::new(Duration::from_secs(600));
    upgrade.learned(OTHER, at(100));
    upgrade.learned(runner_wire::PROTOCOL, at(200));
    assert_eq!(upgrade.deadline(), None);
    upgrade.learned(OTHER, at(300));
    assert_eq!(upgrade.deadline(), Some(at(900)));
}

/// An idle run ends at once; a run in a turn ends when the turn ends, or when the time given is over, whichever is first; and a
/// daemon that can be talked to ends nothing.
#[test]
fn a_run_is_due_when_idle_or_when_its_time_is_over_and_never_when_the_daemon_is_fine() {
    let deadline = Some(at(700));
    assert!(due(deadline, at(100), false), "idle: at once");
    assert!(!due(deadline, at(699), true), "in a turn, with time left");
    assert!(due(deadline, at(700), true), "in a turn, the time is over");
    assert!(due(deadline, at(5000), true), "long over");
    assert!(!due(None, at(5000), true), "nothing learned, nothing due");
    assert!(
        !due(None, at(5000), false),
        "nothing learned, nothing due, idle too"
    );
}
