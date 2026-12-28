//! Stopping and closing: who may, what is recorded, what a stop makes void.

use crate::domain::*;
use crate::testing::*;
use words::domain::{Ending, TurnEnd, Way};

fn refusal<R: std::any::Any + Clone>(told: Told) -> R {
    told.expect_err("refused")
        .rejection::<R>()
        .expect("its own typed refusal")
        .clone()
}

#[test]
fn a_person_stops_a_worker_that_lives() {
    let mut w = World::working();
    let events = w.cmd(stop(person())).expect("stopped");
    assert_eq!(names(&events), ["StopWished", "WorkerStopped"]);
    let WorkerEvent::StopWished(wished) = &events[0] else {
        panic!()
    };
    assert_eq!((wished.run.as_str(), wished.stop_by), (RUN1, at(1_000)));
}

#[test]
fn an_orchestrator_stops_its_own_children_and_nobody_elses() {
    let mut w = World::working();
    let not: NotYourChild = refusal(w.cmd(stop(agent("someone-else"))));
    assert_eq!(
        (
            not.worker.as_str(),
            not.orchestrator.as_str(),
            not.caller.as_str()
        ),
        (WORKER, BOSS, "someone-else")
    );
    let mut mine = World::working();
    assert_eq!(
        names(&mine.cmd(stop(agent(BOSS))).expect("its own child")),
        ["StopWished", "WorkerStopped"]
    );
}

#[test]
fn no_agent_stops_the_worker_of_a_person() {
    let mut w = World::new();
    w.cmd(open_terminal()).expect("opened");
    let not: NotYourChild = refusal(w.cmd(stop(agent(""))));
    assert_eq!(not.worker, WORKER);
    let not: NotYourChild = refusal(w.cmd(CloseWorker {
        caller: agent(BOSS),
        stop_by: at(1_000),
        call: String::new(),
        family: String::new(),
    }));
    assert_eq!(not.caller, BOSS);
}

#[test]
fn a_second_stop_records_nothing() {
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    assert!(w.cmd(stop(person())).expect("stopped").is_empty());
}

#[test]
fn a_stop_that_finds_no_run_still_counts_and_makes_a_due_restart_void() {
    let mut w = World::working();
    w.fact(ended(RUN1, Ending::Killed, 100));
    assert!(w.state().due.is_some());
    let events = w.cmd(stop(person())).expect("stopped");
    assert_eq!(
        names(&events),
        ["WorkerStopped"],
        "no run to wish a stop to"
    );
    assert!(w.state().due.is_none());
    assert!(
        w.fact(alarm("restart", 105)).is_empty(),
        "its alarm is void"
    );
}

#[test]
fn a_run_that_ends_after_a_stop_is_not_started_again() {
    let mut w = World::working();
    w.fact(turn_done(RUN1, &["t1"], TurnEnd::Answered));
    w.cmd(stop(person())).expect("stopped");
    let events = w.fact(ended(RUN1, Ending::Killed, 100));
    assert_eq!(names(&events), ["RunEnded"]);
    let WorkerEvent::RunEnded(end) = &events[0] else {
        panic!()
    };
    assert_eq!(end.cause, Cause::OnPurpose);
    assert!(w.state().again.is_empty());
}

#[test]
fn closing_a_run_that_lives_waits_for_its_end() {
    let mut w = World::working();
    let events = w
        .cmd(CloseWorker {
            caller: person(),
            stop_by: at(1_000),
            call: String::new(),
            family: String::new(),
        })
        .expect("closing");
    assert_eq!(
        names(&events),
        ["StopWished", "WorkerStopped", "CloseAsked"]
    );
    let events = w.fact(ended(RUN1, Ending::Stopped, 100));
    assert_eq!(names(&events), ["RunEnded", "WorkerClosed"]);
    let WorkerEvent::WorkerClosed(closed) = &events[1] else {
        panic!()
    };
    assert_eq!(
        closed.worktree,
        made(),
        "what the worktree's reactor needs is in the event"
    );
}

#[test]
fn closing_a_worker_without_a_run_closes_it_at_once() {
    let mut w = World::working();
    w.fact(ended(RUN1, Ending::Stopped, 100));
    let events = w
        .cmd(CloseWorker {
            caller: agent(BOSS),
            stop_by: at(1_000),
            call: String::new(),
            family: String::new(),
        })
        .expect("closed");
    assert_eq!(names(&events), ["WorkerStopped", "WorkerClosed"]);
    let again = w
        .cmd(CloseWorker {
            caller: person(),
            stop_by: at(1_000),
            call: String::new(),
            family: String::new(),
        })
        .expect_err("a closed worker is closed");
    assert!(again.rejection::<IsClosed>().is_some());
    let stop_again = w
        .cmd(stop(person()))
        .expect_err("a closed worker is not stopped");
    assert!(stop_again.rejection::<IsClosed>().is_some());
}

#[test]
fn the_moment_a_run_has_lived_since_is_the_moment_its_runner_reported() {
    let mut w = World::new();
    w.cmd(open_child()).expect("opened");
    let wished = w.state().live().expect("a run").since;
    w.fact(RecordRunnerConnected {
        at: at(500),
        ..connected(RUN1)
    });
    let live = w.state().live().expect("a run").since;
    assert_eq!(live, at(500));
    assert_ne!(live, wished);
    // A runner that names no moment leaves the wish's.
    let mut w = World::new();
    w.cmd(open_child()).expect("opened");
    let wished = w.state().live().expect("a run").since;
    w.fact(connected(RUN1));
    assert_eq!(w.state().live().expect("a run").since, wished);
}

#[test]
fn a_worker_that_is_in_use_says_since_when_its_runner_reported() {
    let mut w = World::new();
    w.cmd(open_child()).expect("opened");
    w.fact(RecordRunnerConnected {
        at: at(700),
        ..connected(RUN1)
    });
    let in_use: WorkerInUse = refusal(w.cmd(ResumeWorker { times: times() }));
    assert_eq!(in_use.since, at(700));
}

#[test]
fn a_stopped_worker_that_is_closed_needs_no_second_stop() {
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    w.fact(ended(RUN1, Ending::Stopped, 100));
    let events = w
        .cmd(CloseWorker {
            caller: person(),
            stop_by: at(1_000),
            call: String::new(),
            family: String::new(),
        })
        .expect("closed");
    assert_eq!(names(&events), ["WorkerClosed"]);
}

#[test]
fn a_runner_that_is_ended_for_a_stop_it_did_not_confirm_ends_the_run_as_stopped() {
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    let events = w.fact(gone(RUN1, 100));
    assert_eq!(names(&events), ["RunEnded"], "a stop is not started again");
    let WorkerEvent::RunEnded(end) = &events[0] else {
        panic!()
    };
    assert_eq!(end.ending, Ending::Stopped);
    assert_eq!(end.cause, Cause::OnPurpose);
}

/// Nobody outside names a one-off request: to a person or an agent it is no worker, and the daemon alone may stop it.
#[test]
fn a_one_off_request_is_no_worker_to_a_person_or_an_agent_and_the_daemon_alone_may_stop_it() {
    let mut w = World::new();
    w.cmd(open_one_off()).expect("opened");
    w.fact(connected(RUN1));
    for caller in [person(), agent("amber-quiet-heron")] {
        let sent: NoSuchWorker =
            refusal(w.cmd(send("m1", words::domain::Way::Wake, caller.clone())));
        assert_eq!(sent.worker, WORKER);
        let _: NoSuchWorker = refusal(w.cmd(stop(caller.clone())));
        let _: NoSuchWorker = refusal(w.cmd(CloseWorker {
            caller,
            stop_by: at(1_000),
            call: String::new(),
            family: String::new(),
        }));
    }
    let _: NoSuchWorker = refusal(w.cmd(ResumeWorker { times: times() }));
    let daemon = Caller {
        origin: Origin::Daemon,
        worker: String::new(),
    };
    let events = w.cmd(stop(daemon)).expect("the daemon stops it");
    assert_eq!(names(&events), ["StopWished", "WorkerStopped"]);
}

/// A message that waited, was handed to an agent that was going (its turn had ended, the stop was not on record yet) and was never in a
/// turn, is not in the conversation: the run that follows is given it (RUN-FEED-002). Forced in the order of the red record: the
/// turn's end, the hand-over, then the end of the run.
#[test]
fn a_message_handed_over_after_the_last_turn_and_never_taken_goes_to_the_next_run() {
    let mut w = World::working();
    w.cmd(send("m2", Way::Wake, person())).expect("accepted");
    w.fact(turn_done(RUN1, &["t1"], TurnEnd::Cut));
    w.fact(handed(RUN1, "m2"));
    w.cmd(stop(person())).expect("stopped");
    w.fact(ended(RUN1, Ending::Stopped, 100));
    assert_eq!(
        w.state()
            .again
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["m2"]
    );
}

/// What a turn that was cut names is in the conversation, also when it was handed over while the turn ran: it is not given again.
#[test]
fn a_message_that_joined_the_turn_that_was_cut_is_not_given_again() {
    let mut w = World::working();
    w.cmd(send("m2", Way::Steer, person())).expect("accepted");
    w.fact(handed(RUN1, "m2"));
    w.fact(turn_done(RUN1, &["t1", "m2"], TurnEnd::Cut));
    w.cmd(stop(person())).expect("stopped");
    w.fact(ended(RUN1, Ending::Stopped, 100));
    assert!(w.state().again.is_empty());
}

fn closed_world() -> World {
    let mut w = World::working();
    w.fact(ended(RUN1, Ending::Stopped, 100));
    w.cmd(CloseWorker {
        caller: person(),
        stop_by: at(1_000),
        call: String::new(),
        family: String::new(),
    })
    .expect("closed");
    w
}

#[test]
fn how_the_close_of_the_tree_ended_is_recorded_once_and_the_first_answer_stands() {
    let mut w = closed_world();
    let events = w.fact(RecordTreeEnded {
        end: TreeEnd::Kept,
        folder: String::new(),
        ignored: Vec::new(),
        why: String::new(),
    });
    assert_eq!(names(&events), ["TreeEnded"]);
    let again = w.fact(RecordTreeEnded {
        end: TreeEnd::Removed,
        folder: String::new(),
        ignored: Vec::new(),
        why: String::new(),
    });
    assert!(again.is_empty(), "the first answer stands: {again:?}");
}

#[test]
fn the_end_of_a_tree_is_not_recorded_for_a_worker_that_is_open_or_has_no_tree() {
    let mut w = World::working();
    let open = w.fact(RecordTreeEnded {
        end: TreeEnd::Kept,
        folder: String::new(),
        ignored: Vec::new(),
        why: String::new(),
    });
    assert!(
        open.is_empty(),
        "an open worker has no closed tree: {open:?}"
    );
    let mut w = World::new();
    w.cmd(open_terminal()).expect("opened");
    w.cmd(CloseWorker {
        caller: person(),
        stop_by: at(1_000),
        call: String::new(),
        family: String::new(),
    })
    .expect("closed");
    let none = w.fact(RecordTreeEnded {
        end: TreeEnd::Removed,
        folder: String::new(),
        ignored: Vec::new(),
        why: String::new(),
    });
    assert!(
        none.is_empty(),
        "a worker with no tree of its own: {none:?}"
    );
}
