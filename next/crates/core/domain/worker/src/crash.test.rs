//! A crash is any end that nobody asked for: what it leaves due, what is given again, and giving up.

use crate::domain::*;
use crate::testing::*;
use words::domain::{Ending, TurnEnd, Way};

fn restart_due(events: &[WorkerEvent]) -> RestartDue {
    events
        .iter()
        .find_map(|e| {
            if let WorkerEvent::RestartDue(d) = e {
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
        let WorkerEvent::RunEnded(end) = &events[0] else {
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
    let WorkerEvent::RunWished(wished) = &events[0] else {
        panic!()
    };
    assert_eq!(wished.again, ["m1"]);
    assert_eq!(wished.why, Wish::Restart);
    assert_eq!(wished.resume, "conv-1");
    // Wished, it is given to that run: the mark ends when the run hands it over, not when the run is wished (a run that ends before
    // it begins hands over nothing, and the run after it is told the same).
    let events = w.fact(ended(RUN2, Ending::Killed, 110));
    let WorkerEvent::RestartDue(due) = &events[1] else {
        panic!("{events:?}")
    };
    let due = due.at.as_second();
    assert_eq!(
        w.state()
            .again
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["m1"],
        "the run that ended before it began took nothing"
    );
    let wished = w.fact(alarm("restart", due));
    assert_eq!(names(&wished), ["RunWished"], "{wished:?}");
    w.fact(connected(RUN3));
    let taken = w.fact(handed(RUN3, "m1"));
    assert_eq!(names(&taken), ["HandedOver"], "{taken:?}");
    assert!(w.state().again.is_empty(), "handed over: no longer a retry");
}

fn send_done() -> RecordTurnDone {
    turn_done(RUN1, &["t1"], TurnEnd::Answered)
}

/// RUN-FEED-002 (not taken: goes to the worker's next run). A message that the agent did not take is not in its conversation: a stop
/// before any turn of the run was reported does not make it done. It goes to the next run as a retry, marked as cut on purpose, so
/// that the next run asks the conversation: held means taken (and the turn that was cut is not gone on with), not held means given.
/// [Review of 28 December, finding 2. This test said that t1, handed over and no turn reported, "is in the conversation".]
#[test]
fn a_message_handed_over_and_never_in_a_reported_turn_goes_to_the_next_run_after_a_stop() {
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    w.fact(ended(RUN1, Ending::Stopped, 100));
    let events = w.cmd(ResumeWorker { times: times() }).expect("resumed");
    let WorkerEvent::RunWished(wished) = &events[0] else {
        panic!()
    };
    assert_eq!(wished.again, ["t1"], "the agent may never have taken t1");
    assert_eq!(wished.cut, ["t1"], "and it was cut on purpose, not lost");
    assert_eq!(wished.resume, "conv-1");
}

/// "A message whose turn was cut on purpose is not given again": the turn that a report named is in the conversation.
#[test]
fn a_message_that_a_reported_turn_named_and_was_cut_on_purpose_is_not_given_again() {
    let mut w = World::working();
    w.fact(turn_done(RUN1, &["t1"], TurnEnd::Cut));
    w.cmd(stop(person())).expect("stopped");
    w.fact(ended(RUN1, Ending::Stopped, 100));
    let events = w.cmd(ResumeWorker { times: times() }).expect("resumed");
    let WorkerEvent::RunWished(wished) = &events[0] else {
        panic!()
    };
    assert!(wished.again.is_empty(), "t1 is in the conversation");
    assert!(wished.cut.is_empty());
}

/// What a crash gave back is not marked as cut: its turn is gone on with.
#[test]
fn what_a_crash_gives_back_is_not_marked_as_cut() {
    let mut w = World::working();
    w.fact(ended(RUN1, Ending::Killed, 100));
    let events = w.fact(alarm("restart", 105));
    let WorkerEvent::RunWished(wished) = &events[0] else {
        panic!()
    };
    assert_eq!(wished.again, ["t1"]);
    assert!(wished.cut.is_empty());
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
    let WorkerEvent::RunEnded(end) = &events[0] else {
        panic!()
    };
    assert_eq!(end.maybe_lost, ["m1"]);
    let events = w.cmd(ResumeWorker { times: times() }).expect("resumed");
    let WorkerEvent::RunWished(wished) = &events[0] else {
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
        ["WorkerOpened", "MessageAccepted", "RunWished"]
    );
    w.fact(connected(RUN1));
    w.fact(handed(RUN1, "t1"));
    let events = w.fact(ended(RUN1, Ending::Killed, 100));
    assert_eq!(
        names(&events),
        ["RunEnded"],
        "no restart, no entry for the person"
    );
    let WorkerEvent::RunEnded(end) = &events[0] else {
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
    let WorkerEvent::GiveUpDue(due) = &events[1] else {
        panic!()
    };
    assert_eq!((due.at, due.tries), (at(3600), 2));
    assert!(!w.state().given_up, "not before the time");
    let events = w.fact(alarm("give-up", 3600));
    assert_eq!(names(&events), ["WorkerGivenUp"]);
    let WorkerEvent::WorkerGivenUp(up) = &events[0] else {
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
    assert_eq!(names(&events), ["RunEnded", "WorkerGivenUp"]);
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
    let WorkerEvent::RunEnded(end) = &events[0] else {
        panic!()
    };
    assert_eq!(end.cause, Cause::Limit);
}

#[test]
fn a_runner_that_is_gone_is_a_loss_like_any_other_end() {
    let mut w = World::working();
    let events = w.fact(gone(RUN1, 100));
    assert_eq!(names(&events), ["RunEnded", "RestartDue"]);
    let WorkerEvent::RunEnded(end) = &events[0] else {
        panic!()
    };
    assert_eq!(end.ending, Ending::Lost);
    assert!(
        w.fact(ended(RUN1, Ending::Killed, 101)).is_empty(),
        "its own end comes late and counts for nothing"
    );
}

/// A limit that a program waits out is told for the run that lives and for no other, and a run that has ended is not at it.
#[test]
fn a_limit_that_is_waited_out_is_told_for_the_live_run_only() {
    let waiting = |run: &str, until: i64| RecordLimitWaiting {
        run: run.to_owned(),
        until,
    };
    let mut w = World::working();
    let events = w.fact(waiting(RUN1, 900));
    assert_eq!(names(&events), ["LimitWaiting"]);
    assert!(
        w.fact(waiting(RUN2, 900)).is_empty(),
        "a run that is not the live one is not at a limit"
    );
    w.fact(ended(RUN1, Ending::Killed, 100));
    assert!(
        w.fact(waiting(RUN1, 900)).is_empty(),
        "a run that has ended is not at a limit"
    );
}

/// A stop of a worker at its limit leaves nothing due: the restart that the limit planned is void when its time comes.
#[test]
fn a_stop_at_the_limit_voids_the_restart_that_it_planned() {
    let mut w = World::working();
    let mut fact = ended(RUN1, Ending::Limit, 100);
    fact.limit_until = at(900);
    w.fact(fact);
    w.cmd(stop(person())).expect("stopped");
    assert!(
        w.fact(alarm("restart", 900)).is_empty(),
        "what was planned does not outweigh a stop"
    );
}

/// A resume of a worker at its limit starts at once, and the restart that the limit planned finds a run that lives.
#[test]
fn a_resume_at_the_limit_starts_at_once_and_the_planned_restart_starts_nothing_more() {
    let mut w = World::working();
    let mut fact = ended(RUN1, Ending::Limit, 100);
    fact.limit_until = at(900);
    w.fact(fact);
    let events = w.cmd(ResumeWorker { times: times() }).expect("resumed");
    assert_eq!(names(&events), ["RunWished"]);
    assert!(
        w.fact(alarm("restart", 900)).is_empty(),
        "nothing is due any more, so the alarm brings no second run"
    );
}

/// A limit told twice, or one that lifts in the past: the restart is due at the time told, and an alarm for a time that has gone by
/// is the same alarm.
#[test]
fn a_limit_that_lifts_in_the_past_is_due_at_that_time_and_starts_one_run() {
    let mut w = World::working();
    let mut fact = ended(RUN1, Ending::Limit, 1_000);
    fact.limit_until = at(500);
    let events = w.fact(fact);
    assert_eq!(restart_due(&events).at, at(500));
    assert_eq!(names(&w.fact(alarm("restart", 500))), ["RunWished"]);
    assert!(
        w.fact(alarm("restart", 500)).is_empty(),
        "an alarm told twice starts one run"
    );
}

/// A message for a worker at its limit waits: it is accepted and starts nothing, since the restart is due at the time told.
#[test]
fn a_message_for_a_worker_at_its_limit_waits_for_the_restart() {
    let mut w = World::working();
    let mut fact = ended(RUN1, Ending::Limit, 100);
    fact.limit_until = at(900);
    w.fact(fact);
    let events = w.cmd(send("later", Way::Wake, person())).expect("accepted");
    assert_eq!(names(&events), ["MessageAccepted"], "no run is wished");
    assert_eq!(names(&w.fact(alarm("restart", 900))), ["RunWished"]);
}

#[test]
fn a_run_whose_record_cannot_be_opened_is_no_crash_and_leaves_nothing_due() {
    let mut w = World::working();
    let mut fact = ended(RUN1, Ending::RecordDamaged, 100);
    fact.detail = "run record cannot be opened".to_owned();
    let events = w.fact(fact);
    assert_eq!(names(&events), ["RunEnded"], "no restart, no giving up");
    let WorkerEvent::RunEnded(end) = &events[0] else {
        panic!()
    };
    assert_eq!(end.cause, Cause::RecordDamaged);
    assert_eq!(end.detail, "run record cannot be opened");
    assert!(
        w.state().again.is_empty(),
        "nothing was given, so nothing is to be given again"
    );
}

/// An upgrade is no crash: a child that was in a turn goes on at once, with what it was given given again (what its conversation holds
/// is not), and nothing counts toward giving up; an idle child waits for its next message; a person's worker is left to its person.
#[test]
fn a_run_ended_for_an_upgrade_is_restarted_at_once_and_counts_no_try() {
    let mut w = World::working();
    let events = w.fact(ended(RUN1, Ending::Upgrade, 100));
    assert_eq!(names(&events), ["RunEnded", "RestartDue"]);
    let WorkerEvent::RunEnded(end) = &events[0] else {
        panic!()
    };
    assert_eq!(end.cause, Cause::Upgrade);
    assert_eq!(
        restart_due(&events),
        RestartDue {
            at: at(100),
            tries: 0
        },
        "now, and no wait that grows"
    );
    assert_eq!(
        w.state()
            .again
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["t1"]
    );
}

/// An old agent that cannot be ended: the run never began, and is tried again a longest wait after, counting no try toward giving up.
#[test]
fn a_run_that_found_an_old_agent_it_cannot_end_is_tried_again_after_the_longest_wait() {
    let mut w = World::working();
    let events = w.fact(ended(RUN1, Ending::OldAgentRuns, 100));
    assert_eq!(names(&events), ["RunEnded", "RestartDue"]);
    let WorkerEvent::RunEnded(end) = &events[0] else {
        panic!()
    };
    assert_eq!(end.cause, Cause::OldAgentRuns);
    let due = restart_due(&events);
    assert_eq!(due.tries, 0, "no try counts toward giving up");
    assert_eq!(
        due.at,
        at(100 + 60),
        "the longest wait that the times of the worker say (60 seconds in these tests)"
    );
}

// ---- a late hand-over of a run that has ended (review of 28 December, suspicion 11; RUN-FEED-003) ----

/// A person's worker: m1 was posted to run 1, which ended; run 2 is wished. The hand-over of run 1 is told late (the daemon was away): m1
/// is not given to run 2 by itself, and it is told as perhaps lost, so that the person decides (RUN-FEED-003).
#[test]
fn a_late_hand_over_of_an_ended_run_of_a_person_is_perhaps_lost_and_not_given_again() {
    let mut w = World::new();
    w.cmd(open_terminal()).expect("opened");
    w.fact(connected(RUN1));
    w.cmd(send("m1", Way::Wake, person())).expect("posted");
    w.fact(ended(RUN1, Ending::Killed, 100));
    w.cmd(ResumeWorker { times: times() }).expect("resumed");
    let events = w.fact(handed(RUN1, "m1"));
    let [WorkerEvent::MessageMaybeLost(lost)] = &events[..] else {
        panic!("{:?}", names(&events))
    };
    assert_eq!((lost.run.as_str(), lost.message.as_str()), (RUN1, "m1"));
    assert!(!lost.given_twice);
    assert!(w.state().mail.waiting().is_empty(), "not given to run 2");
    // Told again, it is told once.
    assert!(w.fact(handed(RUN1, "m1")).is_empty());
}

/// Run 2 was given m1 before the late hand-over came: it was given twice, and the person is told so.
#[test]
fn a_late_hand_over_of_a_message_that_the_next_run_was_given_says_that_it_was_given_twice() {
    let mut w = World::new();
    w.cmd(open_terminal()).expect("opened");
    w.fact(connected(RUN1));
    w.cmd(send("m1", Way::Wake, person())).expect("posted");
    w.fact(ended(RUN1, Ending::Killed, 100));
    w.cmd(ResumeWorker { times: times() }).expect("resumed");
    w.fact(connected(RUN2));
    w.fact(handed(RUN2, "m1"));
    let events = w.fact(handed(RUN1, "m1"));
    let [WorkerEvent::MessageMaybeLost(lost)] = &events[..] else {
        panic!("{:?}", names(&events))
    };
    assert!(lost.given_twice);
    assert!(
        w.fact(handed(RUN1, "m1")).is_empty(),
        "told once, not at each repeat"
    );
}

/// A child is not a person: what its run lost is gone on with by itself (WORKER-LOST), and a late hand-over of an ended run says nothing.
#[test]
fn a_late_hand_over_of_an_ended_run_of_a_child_says_nothing() {
    let mut w = World::working();
    w.fact(ended(RUN1, Ending::Killed, 100));
    w.fact(alarm("restart", 105));
    assert!(w.fact(handed(RUN1, "t1")).is_empty());
}

/// The record of a lost runner tells the worker its hand-overs before its end (`runner_gone`), and the runner's own dead letters may tell
/// the same ones later: a message that the end already counted as perhaps lost is not told as lost a second time.
#[test]
fn a_hand_over_that_the_end_already_counted_is_not_told_as_perhaps_lost_again() {
    let mut w = World::new();
    w.cmd(open_terminal()).expect("opened");
    w.fact(connected(RUN1));
    w.cmd(send("m1", Way::Wake, person())).expect("posted");
    w.fact(handed(RUN1, "m1"));
    let ended = w.fact(ended(RUN1, Ending::Killed, 100));
    let WorkerEvent::RunEnded(end) = &ended[0] else {
        panic!()
    };
    assert_eq!(end.maybe_lost, ["m1"], "told as perhaps lost by the end");
    w.cmd(ResumeWorker { times: times() }).expect("resumed");
    assert!(w.fact(handed(RUN1, "m1")).is_empty(), "not a second time");
}

/// Review of 28 December (second round), finding 4: a run that fails to begin hands over and answers nothing, so what the stop cut
/// is still cut for the run after it. Its conversation holds the turn, and the agent must not go on with it.
#[test]
fn a_message_cut_on_purpose_stays_cut_when_the_run_that_was_given_it_ends_before_it_begins() {
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    w.fact(ended(RUN1, Ending::Stopped, 100));
    let events = w.cmd(ResumeWorker { times: times() }).expect("resumed");
    let WorkerEvent::RunWished(wished) = &events[0] else {
        panic!()
    };
    assert_eq!(wished.again, ["t1"]);
    assert_eq!(wished.cut, ["t1"]);
    // Run 2 could not begin: it handed over and answered nothing.
    let events = w.fact(ended(RUN2, Ending::Killed, 200));
    assert_eq!(names(&events), ["RunEnded", "RestartDue"]);
    let events = w.fact(alarm("restart", 205));
    let WorkerEvent::RunWished(wished) = &events[0] else {
        panic!("{events:?}")
    };
    assert_eq!(wished.run, RUN3);
    assert_eq!(wished.again, ["t1"], "still a retry");
    assert_eq!(wished.cut, ["t1"], "and still cut on purpose, not lost");
}

/// The marks end when the message is handed over: a run that took it and crashed has the conversation ask for it as for any other.
#[test]
fn the_marks_of_a_message_end_when_a_run_hands_it_over() {
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    w.fact(ended(RUN1, Ending::Stopped, 100));
    w.cmd(ResumeWorker { times: times() }).expect("resumed");
    w.fact(connected(RUN2));
    w.fact(handed(RUN2, "t1"));
    w.fact(ended(RUN2, Ending::Killed, 200));
    let events = w.fact(alarm("restart", 205));
    let WorkerEvent::RunWished(wished) = &events[0] else {
        panic!("{events:?}")
    };
    assert!(wished.cut.is_empty(), "handed over in run 2: no longer cut");
}
