//! Clearing: who may, what the worker records, and what the next conversation begins with.

use crate::domain::*;
use crate::testing::*;
use words::domain::{Ending, TurnEnd, Way};

fn clear(caller: Caller) -> ClearWorker {
    ClearWorker { caller }
}

fn refusal<R: std::any::Any + Clone>(told: Told) -> R {
    told.expect_err("refused")
        .rejection::<R>()
        .expect("its own typed refusal")
        .clone()
}

fn wished(events: &[WorkerEvent]) -> Option<RunWished> {
    events.iter().find_map(|e| match e {
        WorkerEvent::RunWished(w) => Some(w.clone()),
        _ => None,
    })
}

#[test]
fn a_person_and_the_orchestrator_clear_a_child_and_nobody_else() {
    let mut w = World::working();
    let not: NotYourChild = refusal(w.cmd(clear(agent("someone-else"))));
    assert_eq!(not.caller, "someone-else");
    let mut mine = World::working();
    assert_eq!(
        names(&mine.cmd(clear(agent(BOSS))).expect("its own child")),
        ["ClearWished"]
    );
    assert_eq!(
        names(&World::working().cmd(clear(person())).expect("the person")),
        ["ClearWished"]
    );
}

#[test]
fn a_clear_names_the_run_it_ends_and_forgets_the_conversation_at_once() {
    let mut w = World::working();
    assert_eq!(w.state().conversation, "conv-1");
    let events = w.cmd(clear(agent(BOSS))).expect("cleared");
    let WorkerEvent::ClearWished(c) = &events[0] else {
        panic!()
    };
    assert_eq!((c.run.as_str(), c.by.as_str()), (RUN1, BOSS));
    assert_eq!(
        w.state().conversation,
        "",
        "a run that is lost now resumes nothing"
    );
    assert!(
        w.cmd(clear(person())).expect("again").is_empty(),
        "a second clear of the same run records nothing"
    );
}

#[test]
fn a_worker_of_a_person_is_cleared_by_typing() {
    let mut w = World::new();
    w.cmd(open_terminal()).expect("opened");
    let not: NotClearable = refusal(w.cmd(clear(person())));
    assert_eq!(not.worker, WORKER);
}

#[test]
fn a_clear_of_a_worker_that_has_no_run_forgets_the_conversation_and_starts_nothing() {
    let mut w = World::working();
    w.fact(ended(RUN1, Ending::Stopped, 100));
    w.cmd(stop(person())).expect("stopped");
    let events = w.cmd(clear(person())).expect("cleared");
    assert_eq!(names(&events), ["ClearWished"]);
    assert!(wished(&events).is_none());
    assert_eq!(w.state().conversation, "");
    let again = w.cmd(clear(person())).expect("cleared");
    assert!(again.is_empty(), "nothing left to forget");
}

#[test]
fn what_is_sent_after_a_clear_waits_for_the_next_conversation() {
    let mut w = World::working();
    w.cmd(clear(person())).expect("cleared");
    let events = w
        .cmd(send("m2", Way::Interrupt, person()))
        .expect("accepted");
    let WorkerEvent::MessageAccepted(a) = &events[0] else {
        panic!()
    };
    assert_eq!(a.run, "", "not posted to the run that is being cleared");
}

#[test]
fn the_end_of_a_cleared_run_wishes_the_next_one_empty() {
    let mut w = World::working();
    w.fact(turn_done(RUN1, &["t1"], TurnEnd::Answered));
    w.cmd(clear(person())).expect("cleared");
    w.cmd(send("m2", Way::Wake, person())).expect("accepted");
    let events = w.fact(ended(RUN1, Ending::Cleared, 100));
    assert_eq!(names(&events), ["RunEnded", "RunWished"]);
    let WorkerEvent::RunEnded(e) = &events[0] else {
        panic!()
    };
    assert_eq!(e.cause, Cause::Cleared);
    let next = wished(&events).expect("wished");
    assert_eq!((next.run.as_str(), next.why), (RUN2, Wish::Cleared));
    assert_eq!(next.resume, "", "begins empty");
    assert!(next.again.is_empty());
    assert_eq!(
        w.state().mail.waiting().len(),
        1,
        "m2 waits for the new run"
    );
}

#[test]
fn a_run_lost_on_its_way_to_the_clear_has_the_clear_done_all_the_same_at_once() {
    let mut w = World::working();
    w.cmd(clear(person())).expect("cleared");
    let events = w.fact(gone(RUN1, 100));
    assert_eq!(
        names(&events),
        ["RunEnded", "RunWished"],
        "no wait: a clear is asked for"
    );
    let next = wished(&events).expect("wished");
    assert_eq!((next.resume.as_str(), next.why), ("", Wish::Cleared));
}

#[test]
fn what_a_run_lost_on_its_way_to_the_clear_was_given_goes_again_into_the_new_conversation() {
    let mut w = World::working();
    w.cmd(send("m2", Way::Wake, person())).expect("accepted");
    w.fact(handed(RUN1, "m2"));
    w.cmd(clear(person())).expect("cleared");
    let events = w.fact(ended(RUN1, Ending::Killed, 100));
    assert_eq!(wished(&events).expect("wished").again, ["t1", "m2"]);
}

#[test]
fn a_stop_that_crosses_a_clear_is_not_undone_by_it() {
    let mut w = World::working();
    w.cmd(clear(person())).expect("cleared");
    w.cmd(stop(person())).expect("stopped");
    let events = w.fact(ended(RUN1, Ending::Stopped, 100));
    assert_eq!(names(&events), ["RunEnded"], "nothing is started");
    assert_eq!(w.state().conversation, "");
}

#[test]
fn a_late_report_of_the_conversation_of_a_cleared_run_is_ignored() {
    let mut w = World::working();
    w.cmd(clear(person())).expect("cleared");
    assert!(w.fact(started(RUN1, "conv-1b")).is_empty());
    assert_eq!(w.state().conversation, "");
}

#[test]
fn a_clear_while_a_restart_is_due_makes_the_restart_begin_empty() {
    let mut w = World::working();
    w.fact(ended(RUN1, Ending::Killed, 100));
    assert!(w.state().due.is_some());
    let events = w.cmd(clear(person())).expect("cleared");
    assert_eq!(names(&events), ["ClearWished"]);
    assert!(wished(&events).is_none(), "the restart is not hurried");
    assert_eq!(
        wished(&w.fact(alarm("restart", 105)))
            .expect("wished")
            .resume,
        ""
    );
}

#[test]
fn an_upgrade_that_ends_the_run_while_a_clear_waits_for_the_turn_lets_the_clear_be_done() {
    let mut w = World::working();
    w.cmd(clear(person())).expect("cleared");
    let events = w.fact(ended(RUN1, Ending::Upgrade, 100));
    assert_eq!(
        names(&events),
        ["RunEnded", "RunWished"],
        "the new run is the upgrade's and the clear's at once"
    );
    let next = wished(&events).expect("wished");
    assert_eq!(
        (next.resume.as_str(), next.why),
        ("", Wish::Cleared),
        "begins empty"
    );
    let WorkerEvent::RunEnded(e) = &events[0] else {
        panic!()
    };
    assert_eq!(
        e.cause,
        Cause::Upgrade,
        "it is said to have ended for the upgrade"
    );
}

#[test]
fn a_damaged_record_of_the_run_that_was_cleared_starts_nothing_and_the_worker_resumes_empty() {
    let mut w = World::working();
    w.cmd(clear(person())).expect("cleared");
    let events = w.fact(ended(RUN1, Ending::RecordDamaged, 100));
    assert_eq!(
        names(&events),
        ["RunEnded"],
        "nothing starts until the person has it set aside"
    );
    assert!(wished(&events).is_none());
    assert_eq!(w.state().conversation, "");
    let resumed = w.cmd(ResumeWorker { times: times() }).expect("resumed");
    assert_eq!(
        wished(&resumed).expect("wished").resume,
        "",
        "the old conversation does not come back"
    );
}

#[test]
fn an_old_agent_that_runs_where_it_cannot_be_ended_waits_for_the_try_and_the_try_begins_empty() {
    let mut w = World::working();
    w.cmd(clear(person())).expect("cleared");
    let events = w.fact(ended(RUN1, Ending::OldAgentRuns, 100));
    assert_eq!(names(&events), ["RunEnded", "RestartDue"]);
    assert_eq!(
        wished(&w.fact(alarm("restart", 160))).map(|r| r.resume),
        Some(String::new())
    );
}

/// A message that waited, was handed to an agent that was going (its turn had ended) and was never in a turn, is not in the conversation
/// that a clear ends: it reaches the new one, once (RUN-FEED-002 for a clear). Forced in the order of the stop's red record: the turn's
/// end, the hand-over, the clear, the end of the run.
#[test]
fn a_message_handed_over_after_the_last_turn_and_never_taken_reaches_the_new_conversation_once() {
    use words::domain::TurnEnd;
    let mut w = World::working();
    w.cmd(send("m2", Way::Wake, person())).expect("accepted");
    w.fact(turn_done(RUN1, &["t1"], TurnEnd::Answered));
    w.fact(handed(RUN1, "m2"));
    w.cmd(clear(person())).expect("cleared");
    w.fact(ended(RUN1, Ending::Cleared, 100));
    let waiting: Vec<String> = w
        .state()
        .mail
        .waiting()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(waiting, ["m2"], "it waits for the new conversation");
    // Handed to the new run, it is given once and not again at the end of that one.
    w.fact(connected(RUN2));
    w.fact(handed(RUN2, "m2"));
    assert!(w.state().mail.waiting().is_empty());
}

/// What a turn that the clear ended names is in the conversation that is forgotten: it is not given to the new one.
#[test]
fn a_message_that_was_in_a_turn_is_forgotten_with_the_conversation() {
    use words::domain::TurnEnd;
    let mut w = World::working();
    w.cmd(send("m2", Way::Steer, person())).expect("accepted");
    w.fact(handed(RUN1, "m2"));
    w.fact(turn_done(RUN1, &["t1", "m2"], TurnEnd::Cut));
    w.cmd(clear(person())).expect("cleared");
    w.fact(ended(RUN1, Ending::Cleared, 100));
    assert!(w.state().mail.waiting().is_empty());
}

/// Review of 28 December (second round), S2: a stop cut the turn of "t1" on purpose; a clear forgets what the conversation held, and
/// "t1" is not given to the conversation that comes.
#[test]
fn a_message_whose_turn_a_stop_cut_on_purpose_is_not_given_to_the_conversation_that_a_clear_begins()
{
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    w.fact(ended(RUN1, Ending::Stopped, 100));
    w.cmd(clear(person())).expect("cleared");
    let events = w.cmd(ResumeWorker { times: times() }).expect("resumed");
    let wished = wished(&events).expect("a run");
    assert!(
        wished.cut.is_empty(),
        "nothing is cut in a new conversation"
    );
    assert!(wished.again.is_empty(), "t1 is not given again: {wished:?}");
    assert!(
        w.state().mail.waiting().is_empty(),
        "t1 does not wait for the new conversation"
    );
}

/// The same, with a run that lives when the clear comes after the stop was lifted: what the clear's own end gives back goes on to the
/// new conversation, and a stop's cut that stood before it does not.
#[test]
fn a_clear_after_a_stop_gives_the_new_conversation_what_the_clear_cut_and_not_what_the_stop_did() {
    let mut w = World::working();
    w.cmd(stop(person())).expect("stopped");
    w.fact(ended(RUN1, Ending::Stopped, 100));
    w.cmd(ResumeWorker { times: times() }).expect("resumed");
    w.fact(connected(RUN2));
    w.cmd(send("m2", Way::Wake, person())).expect("accepted");
    w.fact(handed(RUN2, "m2"));
    w.cmd(clear(person())).expect("cleared");
    let events = w.fact(ended(RUN2, Ending::Cleared, 200));
    let wished = events
        .iter()
        .find_map(|e| match e {
            WorkerEvent::RunWished(r) => Some(r.clone()),
            _ => None,
        })
        .expect("the new conversation begins");
    assert_eq!(wished.why, Wish::Cleared);
    let waiting: Vec<String> = w
        .state()
        .mail
        .waiting()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        waiting,
        ["m2"],
        "m2 was never taken: the new conversation gets it; t1 is not"
    );
}
