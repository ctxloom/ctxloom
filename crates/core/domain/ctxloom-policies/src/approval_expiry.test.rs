//! The ask-expiry policy's outputs, by the run event that triggers it. The
//! path through the kernel and the clock loop is the wiring's.

use angzarr_embedded::markup::PolicyContext;
use angzarr_embedded::v1::{Cover, EventRef, Sequence, Uuid};
use angzarr_embedded::Timestamp;
use runs::{
    ask_expiry_alarm, ask_expiry_at, AskAnswered, AskExpired, AskWithdrawn, OptionKind, Requester,
    RunAskSettled, RunAskSettledOutcome, RunAsked, RunEvent, RUN_DOMAIN,
};
use scheduler::{stream_for, ArmAlarm, CancelAlarm, SchedulerCommand, Stream};

use super::ArmsExpiry;
use crate::domain::ArmsExpiryPolicy as _;
use crate::testing::sent_as;

const ROOT: [u8; 16] = [9; 16];
const REQUEST: &str = "toolu_1";

fn ctx(recorded: i64) -> PolicyContext {
    let trigger = EventRef {
        stream: Some(Cover {
            aggregate: RUN_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(ROOT)),
            edition: None,
        }),
        sequence: Some(Sequence::at(0)),
    };
    PolicyContext::new(
        trigger,
        Uuid::from_bytes([1; 16]),
        Timestamp {
            seconds: recorded,
            nanos: 5,
        },
    )
}

/// What the policy sends the scheduler for `event`: nothing for an event of the run that is
/// no ask's, which it does not handle.
fn sent(event: impl Into<RunEvent>) -> Vec<(Uuid, SchedulerCommand)> {
    let ctx = ctx(1000);
    let outputs = match event.into() {
        RunEvent::RunAsked(asked) => ArmsExpiry.run_asked(&asked, &ctx),
        RunEvent::RunAskSettled(settled) => ArmsExpiry.run_ask_settled(&settled, &ctx),
        _ => return Vec::new(),
    }
    .expect("the policy never fails");
    sent_as::<SchedulerCommand, _>(outputs)
}

fn target() -> Stream {
    Stream {
        domain: RUN_DOMAIN.to_string(),
        root: ROOT.to_vec(),
        edition: None,
    }
}

fn asked(timeout_seconds: u32) -> RunAsked {
    let session = |id: &str| Requester {
        project_id: "p-1".to_string(),
        session: id.to_string(),
    };
    RunAsked {
        request_id: REQUEST.to_string(),
        ask_id: "ask-tidy-wren".to_string(),
        engine: "claude-code".to_string(),
        root: session("root"),
        tool_name: "Bash".to_string(),
        input_excerpt: "{}".to_string(),
        input_bytes: 2,
        input_sha256: "abc".to_string(),
        timeout_seconds,
        options: Vec::new(),
        name: "projects/amber/approvals/ask-tidy-wren".to_string(),
        child_name: "projects/amber/sessions/brisk".to_string(),
        root_name: "projects/amber/sessions/root".to_string(),
        child: session("child"),
        grant: None,
    }
}

/// An ask with a timeout arms its alarm on the run at the recording instant plus the
/// timeout, under the id the run derived for it.
#[test]
fn an_ask_with_a_time_arms_its_expiry_at_its_recording_plus_its_time() {
    let at = ask_expiry_at(
        Timestamp {
            seconds: 1000,
            nanos: 5,
        },
        300,
    );
    assert_eq!(
        sent(asked(300)),
        vec![(
            stream_for(&target()),
            SchedulerCommand::ArmAlarm(ArmAlarm {
                target: target(),
                alarm_id: ask_expiry_alarm(&ROOT, REQUEST),
                at,
            })
        )]
    );
    assert_eq!(at.seconds, 1300);
}

/// An ask with no timeout arms no alarm: it was expired in its own decide.
#[test]
fn an_ask_with_no_time_arms_nothing() {
    assert_eq!(sent(asked(0)), vec![]);
}

/// An answer or a withdrawal cancels the ask's alarm, and an expiry has nothing left to
/// cancel.
#[test]
fn an_answer_or_a_withdrawal_cancels_the_expiry() {
    let cancel = vec![(
        stream_for(&target()),
        SchedulerCommand::CancelAlarm(CancelAlarm {
            alarm_id: ask_expiry_alarm(&ROOT, REQUEST),
        }),
    )];
    assert_eq!(
        sent(RunAskSettled {
            request_id: REQUEST.to_string(),
            outcome: RunAskSettledOutcome::Answered(AskAnswered {
                option: "allow-once".to_string(),
                kind: OptionKind::AllowOnce,
                message: String::new(),
            }),
        }),
        cancel
    );
    assert_eq!(
        sent(RunAskSettled {
            request_id: REQUEST.to_string(),
            outcome: RunAskSettledOutcome::Withdrawn(AskWithdrawn {
                reason: "steered".to_string(),
            }),
        }),
        cancel
    );
    assert_eq!(
        sent(RunAskSettled {
            request_id: REQUEST.to_string(),
            outcome: RunAskSettledOutcome::Expired(AskExpired {}),
        }),
        vec![]
    );
}

/// An event of the run that is no ask's arms and cancels nothing.
#[test]
fn a_run_event_that_is_no_ask_sends_nothing() {
    assert_eq!(
        sent(runs::RunNoticed {
            notices: Vec::new()
        }),
        vec![]
    );
}
