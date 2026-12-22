//! A run's permission asks: held by the engine's request id, answered once,
//! expired by their own alarm, and withdrawn with the run. A race (an answer
//! after the ask's alarm, a run ending with an ask waiting) is forced by
//! calling the transitions in the race's order.

use angzarr_embedded::Timestamp;

use super::{ask_expiry_alarm, ask_expiry_at};
use crate::aggregate::tests::Run;
use crate::{
    run_root, AnswerRunAsk, ApprovalOption, AskRun, AskStatus, OptionKind, RecordAskAlarmReached,
    RecordRunAskWithdrawn, RecordRunExited, Requester, RunAskSettled, RunAskSettledOutcome,
    RunEvent, RunRejection,
};

const REQUEST: &str = "toolu_01";

fn exited() -> RecordRunExited {
    RecordRunExited {
        detail: String::new(),
        code: 0,
        signal: 0,
        diagnosis: Default::default(),
    }
}

fn option(id: &str, kind: OptionKind, engine_option_id: &str) -> ApprovalOption {
    ApprovalOption {
        id: id.to_string(),
        kind,
        label: String::new(),
        rule: String::new(),
        engine_option_id: engine_option_id.to_string(),
    }
}

fn asked(request_id: &str, timeout_seconds: u32) -> AskRun {
    AskRun {
        request_id: request_id.to_string(),
        ask_id: format!("ask-tidy-{request_id}"),
        engine: "claude-code".to_string(),
        root: Requester {
            project_id: "p".to_string(),
            session: "root".to_string(),
        },
        tool_name: "Bash".to_string(),
        input_excerpt: "ls".to_string(),
        input_bytes: 2,
        input_sha256: String::new(),
        timeout_seconds,
        options: vec![
            option("allow-once", OptionKind::AllowOnce, ""),
            option("deny", OptionKind::RejectOnce, ""),
        ],
        name: format!("projects/p/approvals/ask-tidy-{request_id}"),
        child_name: String::new(),
        root_name: String::new(),
        child: Requester {
            project_id: "p".to_string(),
            session: "child".to_string(),
        },
    }
}

fn answer(request_id: &str, option: &str) -> AnswerRunAsk {
    AnswerRunAsk {
        request_id: request_id.to_string(),
        option: option.to_string(),
        message: String::new(),
    }
}

fn status_of(run: &Run, request_id: &str) -> AskStatus {
    run.state()
        .asks
        .iter()
        .find(|ask| ask.request_id == request_id)
        .map(|ask| ask.status.clone())
        .expect("the run holds the ask")
}

/// The alarm of an ask, as the scheduler delivers it at `at`.
fn due(run: &Run, request_id: &str, at: i64) -> RecordAskAlarmReached {
    let root = run_root(&run.state().session, 1);
    RecordAskAlarmReached {
        alarm_id: ask_expiry_alarm(&root.value, request_id),
        at: Timestamp {
            seconds: at,
            nanos: 0,
        },
    }
}

/// An ask is held by its engine request id, waiting, with the alarm and the
/// instant it runs out (its recording plus its time).
#[test]
fn an_ask_is_held_by_its_request_id_with_its_expiry() {
    let mut run = Run::enqueued();
    let events = run.command(asked(REQUEST, 300)).unwrap();
    assert!(matches!(events.as_slice(), [RunEvent::RunAsked(_)]));
    let state = run.state();
    let ask = &state.asks[0];
    assert_eq!(ask.status, AskStatus::Waiting);
    assert_eq!(
        ask.alarm_id,
        ask_expiry_alarm(&run_root(&state.session, 1).value, REQUEST)
    );
    // The harness stamps the nth command at 100 + n: the enqueue at 101, the ask at 102.
    assert_eq!(
        ask.expires,
        Some(ask_expiry_at(
            Timestamp {
                seconds: 102,
                nanos: 0
            },
            300
        ))
    );
}

/// The same request id asked twice is one ask.
#[test]
fn a_redelivered_ask_is_one_ask() {
    let mut run = Run::enqueued();
    run.command(asked(REQUEST, 300)).unwrap();
    let again = run.command(asked(REQUEST, 300)).unwrap();
    assert!(again.is_empty());
    assert_eq!(run.state().asks.len(), 1);
}

/// An ask with a timeout of 0 is expired in the same decide, and arms no alarm.
#[test]
fn an_ask_with_no_time_is_expired_in_its_own_decide() {
    let mut run = Run::enqueued();
    let events = run.command(asked(REQUEST, 0)).unwrap();
    assert!(matches!(
        events.as_slice(),
        [
            RunEvent::RunAsked(_),
            RunEvent::RunAskSettled(RunAskSettled {
                outcome: RunAskSettledOutcome::Expired(_),
                ..
            })
        ]
    ));
    assert_eq!(status_of(&run, REQUEST), AskStatus::Expired);
    assert!(run.state().asks[0].alarm_id.is_empty());
}

/// An ask on an ended run is refused, coded, and records nothing: the run knows it ended.
#[test]
fn an_ask_on_an_ended_run_is_refused() {
    let mut run = Run::enqueued();
    run.fact(exited(), "exit");
    let (code, _) = run.command(asked(REQUEST, 300)).unwrap_err();
    assert_eq!(code, "runs-ended");
    assert!(run.state().asks.is_empty());
}

/// An answer settles the ask with its option, once.
#[test]
fn an_answer_settles_the_ask_once() {
    let mut run = Run::enqueued();
    run.command(asked(REQUEST, 300)).unwrap();
    let events = run.command(answer(REQUEST, "allow-once")).unwrap();
    assert!(
        matches!(events.as_slice(), [RunEvent::RunAskSettled(RunAskSettled { outcome: RunAskSettledOutcome::Answered(a), .. })] if a.kind == OptionKind::AllowOnce)
    );
    assert_eq!(
        status_of(&run, REQUEST),
        AskStatus::Answered("allow-once".to_string())
    );
    let (code, args) = run.command(answer(REQUEST, "deny")).unwrap_err();
    assert_eq!(code, "runs-ask-settled");
    assert_eq!(args["how"], "answered (allow-once)");
}

/// An answer to an ask the run does not hold is refused as unknown.
#[test]
fn an_answer_to_an_unknown_request_is_refused() {
    let mut run = Run::enqueued();
    let (code, _) = run.command(answer("nope", "allow-once")).unwrap_err();
    assert_eq!(code, "runs-ask-unknown");
}

/// An answer naming an option the ask does not offer is refused, listing what it offers.
#[test]
fn an_answer_naming_an_option_not_offered_is_refused() {
    let mut run = Run::enqueued();
    run.command(asked(REQUEST, 300)).unwrap();
    let (code, args) = run.command(answer(REQUEST, "deny-always")).unwrap_err();
    assert_eq!(code, "runs-ask-option-not-offered");
    assert_eq!(args["offered"], "allow-once, deny");
    assert_eq!(status_of(&run, REQUEST), AskStatus::Waiting);
}

/// A message with an answer to an ask whose option is relayed by its engine's own id is refused.
#[test]
fn a_message_with_an_acp_answer_is_refused() {
    let mut run = Run::enqueued();
    let mut ask = asked(REQUEST, 300);
    ask.engine = "opencode".to_string();
    ask.options = vec![option("allow-once", OptionKind::AllowOnce, "once")];
    run.command(ask).unwrap();
    let mut said = answer(REQUEST, "allow-once");
    said.message = "go on".to_string();
    let (code, args) = run.command(said).unwrap_err();
    assert_eq!(code, "runs-ask-message-not-relayed");
    assert_eq!(args["engine"], "opencode");
}

/// The ask's own alarm, reached at the instant it armed, denies a waiting ask.
#[test]
fn the_asks_alarm_expires_a_waiting_ask() {
    let mut run = Run::enqueued();
    run.command(asked(REQUEST, 300)).unwrap();
    let events = run.fact(due(&run, REQUEST, 402), "alarm:1");
    assert!(matches!(
        events.as_slice(),
        [RunEvent::RunAskSettled(RunAskSettled {
            outcome: RunAskSettledOutcome::Expired(_),
            ..
        })]
    ));
    assert_eq!(status_of(&run, REQUEST), AskStatus::Expired);
}

/// An alarm for another instant, another ask, or a settled ask records nothing.
#[test]
fn an_alarm_that_is_not_the_asks_due_one_records_nothing() {
    let mut run = Run::enqueued();
    run.command(asked(REQUEST, 300)).unwrap();
    assert!(run.fact(due(&run, REQUEST, 999), "alarm:early").is_empty());
    assert!(run.fact(due(&run, "other", 402), "alarm:other").is_empty());
    run.command(answer(REQUEST, "deny")).unwrap();
    assert!(run.fact(due(&run, REQUEST, 402), "alarm:late").is_empty());
    assert_eq!(
        status_of(&run, REQUEST),
        AskStatus::Answered("deny".to_string())
    );
}

/// An answer after the ask expired is refused as settled.
#[test]
fn an_answer_after_expiry_is_refused() {
    let mut run = Run::enqueued();
    run.command(asked(REQUEST, 300)).unwrap();
    run.fact(due(&run, REQUEST, 402), "alarm:1");
    let (code, args) = run.command(answer(REQUEST, "allow-once")).unwrap_err();
    assert_eq!(code, "runs-ask-settled");
    assert_eq!(args["how"], "expired");
}

/// The engine cancelling its call withdraws a waiting ask; a later answer is refused.
#[test]
fn a_withdrawn_ask_refuses_an_answer() {
    let mut run = Run::enqueued();
    run.command(asked(REQUEST, 300)).unwrap();
    let events = run.fact(
        RecordRunAskWithdrawn {
            request_id: REQUEST.to_string(),
            reason: "interrupted".to_string(),
        },
        "w:1",
    );
    assert!(matches!(
        events.as_slice(),
        [RunEvent::RunAskSettled(RunAskSettled {
            outcome: RunAskSettledOutcome::Withdrawn(_),
            ..
        })]
    ));
    let (code, args) = run.command(answer(REQUEST, "allow-once")).unwrap_err();
    assert_eq!(code, "runs-ask-settled");
    assert_eq!(args["how"], "withdrawn");
}

/// A withdrawal of a settled or unknown ask records nothing.
#[test]
fn a_withdrawal_of_a_settled_or_unknown_ask_records_nothing() {
    let mut run = Run::enqueued();
    run.command(asked(REQUEST, 300)).unwrap();
    run.command(answer(REQUEST, "deny")).unwrap();
    let withdraw = |id: &str| RecordRunAskWithdrawn {
        request_id: id.to_string(),
        reason: String::new(),
    };
    assert!(run.fact(withdraw(REQUEST), "w:1").is_empty());
    assert!(run.fact(withdraw("nope"), "w:2").is_empty());
}

/// The run's end withdraws every waiting ask in the same decision, before `RunEnded`.
#[test]
fn the_runs_end_withdraws_the_waiting_asks_with_it() {
    let mut run = Run::enqueued();
    run.command(asked("a", 300)).unwrap();
    run.command(asked("b", 300)).unwrap();
    run.command(answer("a", "deny")).unwrap();
    let events = run.fact(exited(), "exit");
    match events.as_slice() {
        [RunEvent::RunAskSettled(
            w @ RunAskSettled {
                outcome: RunAskSettledOutcome::Withdrawn(_),
                ..
            },
        ), RunEvent::RunEnded(_)] => {
            assert_eq!(w.request_id, "b");
        }
        other => panic!("not the withdrawal then the end: {other:?}"),
    }
    assert_eq!(status_of(&run, "b"), AskStatus::Withdrawn);
    assert_eq!(
        status_of(&run, "a"),
        AskStatus::Answered("deny".to_string())
    );
}

/// A rejection of an ask's answer reads back as the domain's, by its refusal's type.
#[test]
fn an_ask_refusal_reads_back_as_its_rejection() {
    let mut run = Run::enqueued();
    let (code, _) = run.command(answer("x", "deny")).unwrap_err();
    let rejection = RunRejection::AskUnknown {
        request_id: "x".to_string(),
    };
    assert_eq!(coded_diagnostic::Diagnostic::code(&rejection), code);
}

/// An ask's uid is its run and its request id, and reads back as both; text with no run
/// before its first colon names none.
#[test]
fn an_ask_uid_reads_back_as_its_run_and_its_request_id() {
    let run = "0b0b0b0b-0b0b-4b0b-8b0b-0b0b0b0b0b0b";
    let uid = super::ask_uid(run, "toolu:1");
    let (root, request) = super::parse_ask_uid(&uid).expect("a uid");
    assert_eq!(root.to_string(), run);
    assert_eq!(request, "toolu:1");
    assert!(super::parse_ask_uid("not-a-uuid:x").is_none());
    assert!(super::parse_ask_uid(&format!("{run}:")).is_none());
}

/// A fact book carries the fact payload and its external id, which is what makes a
/// resend a duplicate.
#[test]
fn a_fact_book_carries_its_fact_and_its_external_id() {
    use angzarr_embedded::v1::fact_page::Provenance;
    let cover = angzarr_embedded::v1::Cover {
        aggregate: "runs".to_string(),
        root: None,
        edition: None,
    };
    let fact = RecordRunAskWithdrawn {
        request_id: "toolu_1".to_string(),
        reason: "r".to_string(),
    };
    let book = super::fact_book(cover.clone(), &fact, "ask-withdrawn:r:toolu_1");
    assert_eq!(book.cover, Some(cover));
    let page = book.page.unwrap();
    let Some(Provenance::External(origin)) = page.provenance else {
        panic!("not a fact");
    };
    assert_eq!(origin.external_id, "ask-withdrawn:r:toolu_1");
    assert!(page
        .payload
        .unwrap()
        .type_url
        .ends_with("RecordRunAskWithdrawn"));
}
