//! What a row says the worker is doing, for a worker at its provider's usage limit.

use super::*;

fn row() -> ListRow {
    ListRow {
        root: Vec::new(),
        name: "brisk-copper-moth".to_owned(),
        child: true,
        one_off: false,
        orchestrator: "amber-quiet-heron".to_owned(),
        role: "developer".to_owned(),
        program: "claude".to_owned(),
        model: "m".to_owned(),
        folder: "/work".to_owned(),
        branch: String::new(),
        title: String::new(),
        conversation: String::new(),
        run: "brisk-copper-moth.1".to_owned(),
        run_number: 1,
        live: true,
        connected: true,
        unanswered: 1,
        stopping: false,
        stopped: false,
        closing: false,
        closed: false,
        given_up: false,
        due_at: 0,
        tries: 0,
        limit_hit: false,
        since: 100,
    }
}

/// A program that waits out its limit is live, and is shown at it with the time it named, or without one.
#[test]
fn a_live_worker_whose_program_waits_out_its_limit_is_shown_at_it() {
    let mut waiting = row();
    waiting.limit_hit = true;
    waiting.due_at = 900;
    let state = waiting.state();
    assert_eq!(state.kind, StateKind::UsageLimit);
    assert_eq!(state.until, Some(at(900)));
    waiting.due_at = 0;
    let state = waiting.state();
    assert_eq!(state.kind, StateKind::UsageLimit);
    assert_eq!(state.until, None, "the provider named no time");
}

/// A stop is told before the limit: a worker that is being stopped is stopping, whatever it waited for.
#[test]
fn a_stop_outweighs_the_limit_in_what_is_shown() {
    let mut waiting = row();
    waiting.limit_hit = true;
    waiting.due_at = 900;
    waiting.stopping = true;
    assert_eq!(waiting.state().kind, StateKind::Stopping);
}

/// A worker that ended at the limit and is to start again is shown at it until then, as before; one that went on is not at it.
#[test]
fn a_worker_that_ended_at_its_limit_waits_for_its_time_and_one_that_went_on_is_not_at_it() {
    let mut ended = row();
    ended.live = false;
    ended.connected = false;
    ended.limit_hit = true;
    ended.due_at = 900;
    assert_eq!(ended.state().kind, StateKind::UsageLimit);
    let mut on = row();
    on.limit_hit = false;
    assert_ne!(on.state().kind, StateKind::UsageLimit);
}
