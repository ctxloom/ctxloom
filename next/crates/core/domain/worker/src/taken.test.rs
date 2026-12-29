//! A stop or a clear that the run has taken is a fact of the run, told to the worker: the daemon waits for it, and not for the answer of
//! a command that it sent.

use crate::domain::*;
use crate::testing::*;
use words::domain::Ending;

fn stop_taken(run: &str) -> RecordStopTaken {
    RecordStopTaken {
        run: run.to_owned(),
        at: at(50),
    }
}

fn clear_taken(run: &str) -> RecordClearTaken {
    RecordClearTaken {
        run: run.to_owned(),
        at: at(50),
    }
}

#[test]
fn a_stop_that_the_run_took_is_recorded_once() {
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    let events = w.fact(stop_taken(RUN1));
    assert_eq!(names(&events), ["StopTaken"]);
    let WorkerEvent::StopTaken(taken) = &events[0] else {
        panic!()
    };
    assert_eq!((taken.run.as_str(), taken.at), (RUN1, at(50)));
    assert!(
        w.fact(stop_taken(RUN1)).is_empty(),
        "told again, it records nothing"
    );
}

#[test]
fn a_stop_taken_that_no_stop_asked_for_records_nothing() {
    let mut w = World::working();
    assert!(
        w.fact(stop_taken(RUN1)).is_empty(),
        "no stop was wished of this run"
    );
    w.cmd(stop(person())).expect("stopped");
    assert!(
        w.fact(stop_taken(RUN2)).is_empty(),
        "a stop was wished of another run"
    );
}

#[test]
fn a_stop_taken_that_comes_after_the_end_of_its_run_records_nothing() {
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    w.fact(ended(RUN1, Ending::Stopped, 100));
    assert!(w.fact(stop_taken(RUN1)).is_empty());
}

#[test]
fn a_stop_taken_that_comes_after_the_force_is_due_records_nothing() {
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    w.fact(alarm("stop", 1_000));
    assert!(w.fact(stop_taken(RUN1)).is_empty());
}

#[test]
fn a_clear_that_the_run_took_is_recorded_once() {
    let mut w = World::working();
    w.cmd(ClearWorker { caller: person() }).expect("cleared");
    let events = w.fact(clear_taken(RUN1));
    assert_eq!(names(&events), ["ClearTaken"]);
    let WorkerEvent::ClearTaken(taken) = &events[0] else {
        panic!()
    };
    assert_eq!((taken.run.as_str(), taken.at), (RUN1, at(50)));
    assert!(w.fact(clear_taken(RUN1)).is_empty());
}

#[test]
fn a_clear_taken_that_no_clear_asked_for_records_nothing() {
    let mut w = World::working();
    assert!(w.fact(clear_taken(RUN1)).is_empty());
    w.cmd(ClearWorker { caller: person() }).expect("cleared");
    assert!(w.fact(clear_taken(RUN2)).is_empty());
}

#[test]
fn a_clear_taken_that_comes_after_the_end_of_its_run_records_nothing() {
    let mut w = World::working();
    w.cmd(ClearWorker { caller: person() }).expect("cleared");
    w.fact(ended(RUN1, Ending::Stopped, 100));
    assert!(w.fact(clear_taken(RUN1)).is_empty());
}
