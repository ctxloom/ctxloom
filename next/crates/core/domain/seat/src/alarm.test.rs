//! What an alarm says is only that a time came: the state decides whether it still counts.

use crate::domain::*;
use crate::testing::*;
use crate::words::Ending;

fn crashed() -> World {
    let mut w = World::working();
    w.fact(ended("run-1", Ending::Killed, 100));
    w
}

#[test]
fn the_restart_that_is_due_is_wished_when_its_alarm_comes() {
    let mut w = crashed();
    let events = w.fact(alarm("restart", 105));
    assert_eq!(names(&events), ["RunWished"]);
    let SeatEvent::RunWished(wished) = &events[0] else {
        panic!()
    };
    assert_eq!((wished.run.as_str(), wished.why), ("auto-2", Wish::Restart));
    assert!(w.state().due.is_none());
    assert!(
        w.fact(alarm("restart", 105)).is_empty(),
        "told twice, it is wished once"
    );
}

#[test]
fn an_alarm_for_another_instant_is_not_the_one_that_is_due() {
    let mut w = crashed();
    assert!(
        w.fact(alarm("restart", 104)).is_empty(),
        "an alarm that was moved"
    );
    assert!(w.fact(alarm("restart", 106)).is_empty());
    assert!(w.fact(alarm("something-else", 105)).is_empty());
    assert!(w.state().due.is_some(), "what is due is still due");
}

#[test]
fn a_stop_that_crosses_the_alarm_makes_it_void() {
    let mut w = crashed();
    w.cmd(stop(person())).expect("stopped");
    assert!(w.fact(alarm("restart", 105)).is_empty());
}

#[test]
fn a_resume_that_crosses_the_alarm_makes_it_void() {
    let mut w = crashed();
    w.cmd(ResumeSeat {
        run: "run-2".to_string(),
        times: times(),
    })
    .expect("resumed");
    assert!(
        w.fact(alarm("restart", 105)).is_empty(),
        "a second run would be a second agent"
    );
}

#[test]
fn a_closed_seat_is_not_started_by_an_alarm() {
    let mut w = crashed();
    w.cmd(CloseSeat {
        caller: person(),
        stop_by: at(1_000),
    })
    .expect("closed");
    assert!(w.fact(alarm("restart", 105)).is_empty());
}

#[test]
fn a_stop_that_is_not_confirmed_in_time_is_ended_by_force() {
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    assert!(
        w.fact(alarm("stop", 999)).is_empty(),
        "not the instant of this stop"
    );
    let events = w.fact(alarm("stop", 1_000));
    assert_eq!(names(&events), ["StopOverdue"]);
    let SeatEvent::StopOverdue(overdue) = &events[0] else {
        panic!()
    };
    assert_eq!(overdue.run, "run-1");
    assert!(w.fact(alarm("stop", 1_000)).is_empty(), "once");
}

#[test]
fn a_stop_that_was_confirmed_has_nothing_overdue() {
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    w.fact(ended("run-1", Ending::Stopped, 100));
    assert!(w.fact(alarm("stop", 1_000)).is_empty());
}

#[test]
fn a_stop_of_an_earlier_run_is_nothing_to_a_later_one() {
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    w.fact(ended("run-1", Ending::Stopped, 100));
    w.cmd(ResumeSeat {
        run: "run-2".to_string(),
        times: times(),
    })
    .expect("resumed");
    w.fact(connected("run-2"));
    assert!(w.fact(alarm("stop", 1_000)).is_empty());
}
