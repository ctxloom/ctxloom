use std::time::{Duration, Instant};

use held_projection::holding::{Hold, Side};

use super::{HoldWatch, HOLD_LIMIT};

fn hold(id: u64, what: &'static str) -> Hold {
    Hold {
        id,
        what,
        thread: "tokio-runtime-worker (ThreadId(7))".to_string(),
        side: Side::Task,
    }
}

/// A watcher over holds looked at on a clock the test moves.
struct Clock {
    watch: HoldWatch,
    t0: Instant,
}

impl Clock {
    fn new() -> Clock {
        Clock {
            watch: HoldWatch::default(),
            t0: Instant::now(),
        }
    }

    fn look(&mut self, secs: u64, live: Vec<Hold>) -> Vec<String> {
        let mut lines = Vec::new();
        let at = self.t0 + Duration::from_secs(secs);
        self.watch
            .look(live, at, &mut |line: &str| lines.push(line.to_string()));
        lines
    }
}

const PAST: u64 = HOLD_LIMIT.as_secs() + 2;

/// A hold seen past the limit is reported with its lock name, its holder thread and its age, which
/// is what a wedge diagnosis needs.
#[test]
fn a_hold_seen_past_the_limit_is_said_with_its_lock_its_holder_and_its_age() {
    let mut clock = Clock::new();
    assert!(
        clock.look(0, vec![hold(1, "daemon-board")]).is_empty(),
        "young"
    );
    let lines = clock.look(PAST, vec![hold(1, "daemon-board")]);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("daemon-board")
            && lines[0].contains("tokio-runtime-worker (ThreadId(7))")
            && lines[0].contains(&format!("{PAST}s")),
        "{lines:?}"
    );
}

/// A long hold is reported once while it lasts, not at every look.
#[test]
fn a_hold_already_said_is_not_said_again() {
    let mut clock = Clock::new();
    clock.look(0, vec![hold(1, "round")]);
    assert_eq!(clock.look(PAST, vec![hold(1, "round")]).len(), 1);
    assert!(clock.look(PAST + 1, vec![hold(1, "round")]).is_empty());
}

/// The end of a reported long hold is reported too, once, so a stall that cleared is not mistaken
/// for a wedge.
#[test]
fn a_said_hold_that_ends_is_said_to_have_ended() {
    let mut clock = Clock::new();
    clock.look(0, vec![hold(1, "round")]);
    clock.look(PAST, vec![hold(1, "round")]);
    let lines = clock.look(PAST + 1, Vec::new());
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(
        lines[0].contains("round") && lines[0].contains("no longer"),
        "{lines:?}"
    );
    assert!(clock.look(PAST + 2, Vec::new()).is_empty(), "said once");
}

/// A hold that ends before it was reported leaves no line, since it was no long hold.
#[test]
fn a_hold_that_ends_young_is_not_said_at_all() {
    let mut clock = Clock::new();
    clock.look(0, vec![hold(1, "round")]);
    assert!(clock.look(1, Vec::new()).is_empty());
}

/// A new hold of the same lock is a new finding, reported in its own turn after the first one
/// ended.
#[test]
fn another_hold_of_the_same_lock_is_a_new_finding() {
    let mut clock = Clock::new();
    clock.look(0, vec![hold(1, "round")]);
    clock.look(PAST, vec![hold(1, "round")]);
    let lines = clock.look(PAST + 1, vec![hold(2, "round")]);
    assert_eq!(lines.len(), 1, "the first ended: {lines:?}");
    let later = clock.look(PAST + 1 + PAST, vec![hold(2, "round")]);
    assert_eq!(later.len(), 1, "the second is said in its turn: {later:?}");
}

/// The warning says whether the hold was taken on the blocking side or in a task on an async
/// worker, since only the latter parks a worker.
#[test]
fn a_hold_said_past_the_limit_says_on_which_side_it_was_taken() {
    let mut clock = Clock::new();
    let on = |side| Hold {
        side,
        ..hold(1, "session-index")
    };
    clock.look(0, vec![on(Side::Blocking)]);
    let lines = clock.look(PAST, vec![on(Side::Blocking)]);
    assert!(lines[0].contains("on the blocking side"), "{lines:?}");
    let mut clock = Clock::new();
    clock.look(0, vec![on(Side::Task)]);
    let lines = clock.look(PAST, vec![on(Side::Task)]);
    assert!(
        lines[0].contains("in a task on an async worker"),
        "{lines:?}"
    );
}
