//! A crash is any end that nobody asked for: what it leaves due, what is given again, and giving up.

use crate::domain::*;
use crate::testing::*;
use crate::words::{Ending, TurnEnd, Way};

fn restart_due(events: &[SeatEvent]) -> RestartDue {
    events
        .iter()
        .find_map(|e| {
            if let SeatEvent::RestartDue(d) = e {
                Some(d.clone())
            } else {
                None
            }
        })
        .expect("a restart is due")
}

#[test]
fn an_agent_that_ends_in_a_turn_has_crashed_whatever_its_code() {
    for (ending, code) in [
        (Ending::Exited, 0),
        (Ending::Exited, 3),
        (Ending::Killed, 0),
        (Ending::Lost, 0),
        (Ending::CouldNotStart, 1),
    ] {
        let mut w = World::working();
        let mut fact = ended(RUN1, ending, 100);
        fact.code = code;
        let events = w.fact(fact);
        assert_eq!(
            names(&events),
            ["RunEnded", "RestartDue"],
            "{ending:?} {code}"
        );
        let SeatEvent::RunEnded(end) = &events[0] else {
            panic!()
        };
        assert_eq!(end.cause, Cause::Crash);
        assert_eq!(
            w.state()
                .again
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            ["t1"],
            "what was not answered is to be given again"
        );
        assert_eq!(
            restart_due(&events),
            RestartDue {
                at: at(105),
                tries: 1
            }
        );
    }
}

#[test]
fn the_waits_grow_and_stay_under_the_longest() {
    let mut w = World::working();
    let mut when = 100;
    let mut waits = Vec::new();
    for n in 1..=6 {
        let run = crate::testing::run(n);
        let events = w.fact(ended(&run, Ending::Killed, when));
        let due = restart_due(&events);
        waits.push(due.at.as_second() - when);
        assert_eq!(due.tries, n);
        // Its alarm comes, a run is wished, and it crashes again at once.
        let wished = w.fact(alarm("restart", due.at.as_second()));
        assert_eq!(names(&wished), ["RunWished"]);
        w.fact(handed(&crate::testing::run(n + 1), "t1"));
        when = due.at.as_second();
    }
    assert_eq!(waits, [5, 10, 20, 40, 60, 60]);
}

#[test]
fn a_crash_gives_back_what_was_given_and_not_answered_marked_as_a_retry() {
    let mut w = World::working();
    w.cmd(send("m1", Way::Steer, person())).expect("accepted");
    w.fact(handed(RUN1, "m1"));
    w.fact(send_done());
    let events = w.fact(ended(RUN1, Ending::Killed, 100));
    assert_eq!(names(&events), ["RunEnded", "RestartDue"]);
    let events = w.fact(alarm("restart", 105));
    let SeatEvent::RunWished(wished) = &events[0] else {
        panic!()
    };
    assert_eq!(wished.again, ["m1"]);
    assert_eq!(wished.why, Wish::Restart);
    assert_eq!(wished.resume, "conv-1");
    // Wished, it is given to that run once and not again.
    w.fact(ended(RUN2, Ending::Killed, 110));
    assert!(
        w.state().again.is_empty(),
        "the new run was given nothing yet"
    );
}

fn send_done() -> RecordTurnDone {
    turn_done(RUN1, &["t1"], TurnEnd::Answered)
}

#[test]
fn a_message_that_was_cut_on_purpose_is_not_given_again() {
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    w.fact(ended(RUN1, Ending::Stopped, 100));
    let events = w.cmd(ResumeSeat { times: times() }).expect("resumed");
    let SeatEvent::RunWished(wished) = &events[0] else {
        panic!()
    };
    assert!(wished.again.is_empty(), "t1 is in the conversation");
    assert_eq!(wished.resume, "conv-1");
}

#[test]
fn a_child_that_ends_idle_waits_for_its_next_message() {
    let mut w = World::working();
    w.fact(turn_done(RUN1, &["t1"], TurnEnd::Answered));
    let events = w.fact(ended(RUN1, Ending::Killed, 100));
    assert_eq!(names(&events), ["RunEnded"]);
    assert!(w.state().due.is_none());
}

#[test]
fn a_child_that_ends_with_a_message_waiting_is_started_again_for_it() {
    let mut w = World::working();
    w.fact(turn_done(RUN1, &["t1"], TurnEnd::Answered));
    w.cmd(send("m1", Way::Wake, person()))
        .expect("posted to the run");
    let events = w.fact(ended(RUN1, Ending::Exited, 100));
    assert_eq!(names(&events), ["RunEnded", "RestartDue"]);
}

#[test]
fn a_person_whose_agent_crashed_in_a_turn_is_asked_and_nothing_is_started() {
    let mut w = World::new();
    w.cmd(open_terminal()).expect("opened");
    w.fact(connected(RUN1));
    w.cmd(send("m1", Way::Wake, person())).expect("posted");
    w.fact(handed(RUN1, "m1"));
    let events = w.fact(ended(RUN1, Ending::Killed, 100));
    assert_eq!(names(&events), ["RunEnded"]);
    let SeatEvent::RunEnded(end) = &events[0] else {
        panic!()
    };
    assert_eq!(end.maybe_lost, ["m1"]);
    let events = w.cmd(ResumeSeat { times: times() }).expect("resumed");
    let SeatEvent::RunWished(wished) = &events[0] else {
        panic!()
    };
    assert!(
        wished.again.is_empty(),
        "nothing is repeated without the person"
    );
}

/// A one-off request has no next run, and nobody to ask: its own process says how it ended.
#[test]
fn a_one_off_request_whose_agent_crashed_in_its_turn_leaves_nothing_due_and_nothing_to_ask() {
    let mut w = World::new();
    let opened = w.cmd(open_one_off()).expect("opened");
    assert_eq!(
        names(&opened),
        ["SeatOpened", "MessageAccepted", "RunWished"]
    );
    w.fact(connected(RUN1));
    w.fact(handed(RUN1, "t1"));
    let events = w.fact(ended(RUN1, Ending::Killed, 100));
    assert_eq!(
        names(&events),
        ["RunEnded"],
        "no restart, no entry for the person"
    );
    let SeatEvent::RunEnded(end) = &events[0] else {
        panic!()
    };
    assert!(end.maybe_lost.is_empty());
    assert_eq!(end.cause, Cause::Crash);
}

#[test]
fn an_answered_turn_ends_a_run_of_crashes() {
    let mut w = World::working();
    let due = restart_due(&w.fact(ended(RUN1, Ending::Killed, 100)));
    w.fact(alarm("restart", due.at.as_second()));
    w.fact(handed(RUN2, "t1"));
    w.fact(turn_done(RUN2, &["t1"], TurnEnd::Answered));
    w.cmd(send("m1", Way::Wake, person())).expect("accepted");
    w.fact(handed(RUN2, "m1"));
    let due = restart_due(&w.fact(ended(RUN2, Ending::Killed, 200)));
    assert_eq!(due.tries, 1, "counted from the new first crash");
}

#[test]
fn giving_up_is_due_when_the_next_try_would_fall_after_it_and_is_recorded_when_it_comes() {
    let mut w = World::working();
    w.fact(ended(RUN1, Ending::Killed, 0));
    // The give-up time is 3600; a crash at 3580 would try at 3585, one at 3598 would try at 3603.
    w.fact(alarm("restart", 5));
    w.fact(handed(RUN2, "t1"));
    let events = w.fact(ended(RUN2, Ending::Killed, 3598));
    assert_eq!(names(&events), ["RunEnded", "GiveUpDue"]);
    let SeatEvent::GiveUpDue(due) = &events[1] else {
        panic!()
    };
    assert_eq!((due.at, due.tries), (at(3600), 2));
    assert!(!w.state().given_up, "not before the time");
    let events = w.fact(alarm("give-up", 3600));
    assert_eq!(names(&events), ["SeatGivenUp"]);
    let SeatEvent::SeatGivenUp(up) = &events[0] else {
        panic!()
    };
    assert_eq!(up.after, secs(3600));
    assert!(w.state().given_up);
}

#[test]
fn a_crash_after_the_time_gives_up_at_once() {
    let mut w = World::working();
    w.fact(ended(RUN1, Ending::Killed, 0));
    w.fact(alarm("restart", 5));
    w.fact(handed(RUN2, "t1"));
    let events = w.fact(ended(RUN2, Ending::Killed, 4000));
    assert_eq!(names(&events), ["RunEnded", "SeatGivenUp"]);
    assert!(w.fact(alarm("restart", 4005)).is_empty());
}

#[test]
fn a_usage_limit_that_names_its_time_restarts_then_and_is_no_crash() {
    let mut w = World::working();
    let mut fact = ended(RUN1, Ending::Limit, 100);
    fact.limit_until = at(900);
    let events = w.fact(fact);
    assert_eq!(names(&events), ["RunEnded", "RestartDue"]);
    assert_eq!(
        restart_due(&events),
        RestartDue {
            at: at(900),
            tries: 0
        }
    );
    let SeatEvent::RunEnded(end) = &events[0] else {
        panic!()
    };
    assert_eq!(end.cause, Cause::Limit);
}

#[test]
fn a_runner_that_is_gone_is_a_loss_like_any_other_end() {
    let mut w = World::working();
    let events = w.fact(gone(RUN1, 100));
    assert_eq!(names(&events), ["RunEnded", "RestartDue"]);
    let SeatEvent::RunEnded(end) = &events[0] else {
        panic!()
    };
    assert_eq!(end.ending, Ending::Lost);
    assert!(
        w.fact(ended(RUN1, Ending::Killed, 101)).is_empty(),
        "its own end comes late and counts for nothing"
    );
}
