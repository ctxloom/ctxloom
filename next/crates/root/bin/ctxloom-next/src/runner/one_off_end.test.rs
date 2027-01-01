//! How a request ended, from what its run recorded and what only this process knows.

use run_v2::domain::{AskEnded, AskHow, AskRaised, RunEnded, RunEvent, TurnEnded, Who};
use words_v2::domain::{Ending, TurnHow};
use worker_cli::{OneOffHow, StartRefusal};

use super::super::{Done, StartRefused};
use super::end_of;

fn turn(how: TurnHow, text: &str) -> RunEvent {
    TurnEnded {
        turn: 1,
        how,
        settles: vec![],
        text: text.to_owned(),
        goes_on: false,
        run: "call-1.1".to_owned(),
        took: vec![],
        on_purpose: false,
        prompt: String::new(),
    }
    .into()
}

fn ended(how: Ending, code: i32, signal: i32, until: i64) -> RunEvent {
    RunEnded {
        how,
        code,
        signal,
        until: angzarr_embedded::Timestamp::constant(until, 0),
        differs: vec![],
        goes_on_as: String::new(),
        left: false,
        turn_completed: false,
        turn_cut: false,
        run: "call-1.1".to_owned(),
        reason: String::new(),
    }
    .into()
}

fn done(events: Vec<RunEvent>) -> Done {
    Done {
        events,
        refused: None,
        signalled: None,
        told: true,
        trouble: None,
    }
}

#[test]
fn a_completed_turn_is_the_answer_and_a_failed_one_is_not() {
    let answered = end_of(
        "call-1.1",
        &done(vec![
            turn(TurnHow::Completed, "the tests pass"),
            ended(Ending::Closed, 0, 0, 0),
        ]),
    );
    assert_eq!(answered.how, OneOffHow::Answered);
    assert_eq!(answered.answer, "the tests pass");
    let failed = end_of(
        "call-1.1",
        &done(vec![
            turn(TurnHow::Failed, "the provider said no"),
            ended(Ending::Closed, 0, 0, 0),
        ]),
    );
    let OneOffHow::Failed { why } = failed.how else {
        panic!("failed")
    };
    assert!(why.contains("the provider said no"), "{why}");
    assert_eq!(failed.answer, "");
    // A turn that was cut or interrupted answers nothing either.
    for how in [TurnHow::Cut, TurnHow::Interrupted] {
        let end = end_of(
            "call-1.1",
            &done(vec![turn(how, "half"), ended(Ending::Stopped, 0, 0, 0)]),
        );
        assert!(matches!(end.how, OneOffHow::Failed { .. }), "{how:?}");
        assert_eq!(end.answer, "");
    }
}

#[test]
fn the_limit_comes_out_with_its_time_and_without_one_when_none_was_named() {
    let with = end_of(
        "call-1.1",
        &done(vec![
            turn(TurnHow::Limit, ""),
            ended(Ending::Limit, 0, 0, 3600),
        ]),
    );
    assert_eq!(
        with.how,
        OneOffHow::UsageLimit {
            lifts_at: Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(3600))
        }
    );
    let without = end_of("call-1.1", &done(vec![ended(Ending::Limit, 0, 0, 0)]));
    assert_eq!(without.how, OneOffHow::UsageLimit { lifts_at: None });
}

#[test]
fn an_ask_that_nobody_answered_names_what_the_agent_asked_to_run() {
    let events = vec![
        AskRaised {
            call: "toolu_1".to_owned(),
            tool: "Bash".to_owned(),
            input: "touch hi.txt".to_owned(),
            options: vec![],
            when: angzarr_embedded::Timestamp::UNIX_EPOCH,
            until: angzarr_embedded::Timestamp::UNIX_EPOCH,
        }
        .into(),
        AskEnded {
            call: "toolu_1".to_owned(),
            how: AskHow::Declined,
            option: String::new(),
            who: Who::Process,
        }
        .into(),
        ended(Ending::AskUnanswered, 0, 0, 0),
    ];
    let end = end_of("call-1.1", &done(events));
    assert_eq!(
        end.how,
        OneOffHow::UnansweredAsk {
            call: "toolu_1".to_owned(),
            tool: "Bash".to_owned(),
            input: "touch hi.txt".to_owned()
        }
    );
}

#[test]
fn a_signal_and_a_refused_start_come_before_what_the_run_recorded() {
    let mut signalled = done(vec![ended(Ending::Stopped, 0, 0, 0)]);
    signalled.signalled = Some(2);
    assert_eq!(
        end_of("call-1.1", &signalled).how,
        OneOffHow::Signalled { signal: 2 }
    );
    let mut refused = done(vec![]);
    refused.refused = Some(StartRefused {
        why: "no-such-role".to_owned(),
        detail: String::new(),
        advice: "write the role".to_owned(),
    });
    assert_eq!(
        end_of("call-1.1", &refused).how,
        OneOffHow::Refused(StartRefusal {
            why: "no-such-role".to_owned(),
            detail: String::new(),
            advice: "write the role".to_owned()
        })
    );
}

#[test]
fn an_end_with_no_answer_says_why() {
    let mut said = ended(Ending::CouldNotStart, 0, 0, 0);
    if let RunEvent::RunEnded(e) = &mut said {
        e.reason = "no such program".to_owned();
    }
    let OneOffHow::Failed { why } = end_of("call-1.1", &done(vec![said])).how else {
        panic!("failed")
    };
    assert!(why.contains("no such program"), "{why}");
    let OneOffHow::Failed { why } =
        end_of("call-1.1", &done(vec![ended(Ending::Killed, 0, 9, 0)])).how
    else {
        panic!("failed")
    };
    assert!(why.contains("signal 9"), "{why}");
    let OneOffHow::Failed { why } =
        end_of("call-1.1", &done(vec![ended(Ending::Exited, 3, 0, 0)])).how
    else {
        panic!("failed")
    };
    assert!(why.contains("code 3"), "{why}");
}

/// An agent that the runtime ended for want of memory says so in the end: the words are the box's, and "memory" is in them.
#[test]
fn an_agent_that_ran_out_of_memory_has_an_end_that_says_memory() {
    let mut said = ended(Ending::Exited, 137, 0, 0);
    if let RunEvent::RunEnded(e) = &mut said {
        e.reason =
            "memory: a program in the agent's container wanted more than the container may have"
                .to_owned();
    }
    let start = done(vec![said]);
    let OneOffHow::Failed { why } = end_of("call-1.1", &start).how else {
        panic!("failed")
    };
    assert!(why.contains("code 137") && why.contains("memory"), "{why}");
}
