use std::time::Duration;

use held_projection::holding::Hold;

use super::HoldWatch;

fn hold(id: u64, what: &'static str, secs: u64) -> Hold {
    Hold {
        id,
        what,
        thread: "tokio-runtime-worker (ThreadId(7))".to_string(),
        held_for: Duration::from_secs(secs),
    }
}

fn said(watch: &mut HoldWatch, over: Vec<Hold>) -> Vec<String> {
    let mut lines = Vec::new();
    watch.look(over, &mut |line: &str| lines.push(line.to_string()));
    lines
}

// The warning names the lock, the holder and how long: what a wedge needs.
#[test]
fn a_hold_past_the_limit_is_said_with_its_lock_its_holder_and_its_age() {
    let mut watch = HoldWatch::default();
    let lines = said(&mut watch, vec![hold(1, "daemon-board", 7)]);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("daemon-board")
            && lines[0].contains("tokio-runtime-worker (ThreadId(7))")
            && lines[0].contains("7s"),
        "{lines:?}"
    );
}

// A hold is said once while it lasts, not at every look.
#[test]
fn a_hold_already_said_is_not_said_again() {
    let mut watch = HoldWatch::default();
    said(&mut watch, vec![hold(1, "round", 6)]);
    assert!(said(&mut watch, vec![hold(1, "round", 7)]).is_empty());
}

// The end of a long hold is said too: a stall that cleared is not a wedge.
#[test]
fn a_said_hold_that_ends_is_said_to_have_ended() {
    let mut watch = HoldWatch::default();
    said(&mut watch, vec![hold(1, "round", 6)]);
    let lines = said(&mut watch, Vec::new());
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("round") && lines[0].contains("no longer"),
        "{lines:?}"
    );
    assert!(said(&mut watch, Vec::new()).is_empty(), "said once");
}

#[test]
fn another_hold_of_the_same_lock_is_a_new_finding() {
    let mut watch = HoldWatch::default();
    said(&mut watch, vec![hold(1, "round", 6)]);
    let lines = said(&mut watch, vec![hold(2, "round", 6)]);
    assert_eq!(
        lines.len(),
        2,
        "the first ended, the second begins: {lines:?}"
    );
}
