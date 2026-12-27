//! Stopping and closing: who may, what is recorded, what a stop makes void.

use crate::domain::*;
use crate::testing::*;
use crate::words::Ending;

fn refusal<R: std::any::Any + Clone>(told: Told) -> R {
    told.expect_err("refused")
        .rejection::<R>()
        .expect("its own typed refusal")
        .clone()
}

#[test]
fn a_person_stops_a_seat_that_lives() {
    let mut w = World::working();
    let events = w.cmd(stop(person())).expect("stopped");
    assert_eq!(names(&events), ["StopWished", "SeatStopped"]);
    let SeatEvent::StopWished(wished) = &events[0] else {
        panic!()
    };
    assert_eq!((wished.run.as_str(), wished.stop_by), ("run-1", at(1_000)));
}

#[test]
fn an_orchestrator_stops_its_own_children_and_nobody_elses() {
    let mut w = World::working();
    let not: NotYourChild = refusal(w.cmd(stop(agent("someone-else"))));
    assert_eq!(
        (
            not.seat.as_str(),
            not.orchestrator.as_str(),
            not.caller.as_str()
        ),
        (SEAT, BOSS, "someone-else")
    );
    let mut mine = World::working();
    assert_eq!(
        names(&mine.cmd(stop(agent(BOSS))).expect("its own child")),
        ["StopWished", "SeatStopped"]
    );
}

#[test]
fn no_agent_stops_the_seat_of_a_person() {
    let mut w = World::new();
    w.cmd(open_terminal()).expect("opened");
    let not: NotYourChild = refusal(w.cmd(stop(agent(""))));
    assert_eq!(not.seat, SEAT);
    let not: NotYourChild = refusal(w.cmd(CloseSeat {
        caller: agent(BOSS),
        stop_by: at(1_000),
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
    w.fact(ended("run-1", Ending::Killed, 100));
    assert!(w.state().due.is_some());
    let events = w.cmd(stop(person())).expect("stopped");
    assert_eq!(names(&events), ["SeatStopped"], "no run to wish a stop to");
    assert!(w.state().due.is_none());
    assert!(
        w.fact(alarm("restart", 105)).is_empty(),
        "its alarm is void"
    );
}

#[test]
fn a_run_that_ends_after_a_stop_is_not_started_again() {
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    let events = w.fact(ended("run-1", Ending::Killed, 100));
    assert_eq!(names(&events), ["RunEnded"]);
    let SeatEvent::RunEnded(end) = &events[0] else {
        panic!()
    };
    assert_eq!(end.cause, Cause::OnPurpose);
    assert!(end.again.is_empty());
}

#[test]
fn closing_a_run_that_lives_waits_for_its_end() {
    let mut w = World::working();
    let events = w
        .cmd(CloseSeat {
            caller: person(),
            stop_by: at(1_000),
        })
        .expect("closing");
    assert_eq!(names(&events), ["StopWished", "SeatStopped", "CloseAsked"]);
    let events = w.fact(ended("run-1", Ending::Stopped, 100));
    assert_eq!(names(&events), ["RunEnded", "SeatClosed"]);
    let SeatEvent::SeatClosed(closed) = &events[1] else {
        panic!()
    };
    assert_eq!(
        closed.worktree,
        made(),
        "what the worktree's reactor needs is in the event"
    );
}

#[test]
fn closing_a_seat_without_a_run_closes_it_at_once() {
    let mut w = World::working();
    w.fact(ended("run-1", Ending::Stopped, 100));
    let events = w
        .cmd(CloseSeat {
            caller: agent(BOSS),
            stop_by: at(1_000),
        })
        .expect("closed");
    assert_eq!(names(&events), ["SeatStopped", "SeatClosed"]);
    assert!(
        w.cmd(CloseSeat {
            caller: person(),
            stop_by: at(1_000)
        })
        .expect("closed")
        .is_empty(),
        "closed for good"
    );
}

#[test]
fn a_stopped_seat_that_is_closed_needs_no_second_stop() {
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    w.fact(ended("run-1", Ending::Stopped, 100));
    let events = w
        .cmd(CloseSeat {
            caller: person(),
            stop_by: at(1_000),
        })
        .expect("closed");
    assert_eq!(names(&events), ["SeatClosed"]);
}
