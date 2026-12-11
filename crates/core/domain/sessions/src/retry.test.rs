//! A titler's backoff through the scheduler: what the policy sends it for a
//! failure, and what the session records for the alarm reached.

use angzarr_embedded::markup::{pack_message, Commands, Policy, PolicyContext};
use angzarr_embedded::v1::{Cover, EventRef, Uuid};
use angzarr_embedded::{Payload as _, Timestamp};
use scheduler::{
    stream_for, ArmAlarm, RecordAlarmReached, SchedulerAggregate, SchedulerCommand, Stream,
};

use super::{title_backoff_seconds, title_retry_alarm, title_retry_at, ArmsTitleRetry};
use crate::aggregate::tests::Session;
use crate::{RecordTitleFailed, SessionEvent, TitleFailed, TitleFailureKind, SESSION_DOMAIN};

const ROOT: [u8; 16] = [7; 16];

fn ctx(recorded: i64) -> PolicyContext {
    let trigger = EventRef {
        stream: Some(Cover {
            domain: SESSION_DOMAIN.to_string(),
            root: Some(Uuid::from_bytes(ROOT)),
            edition: None,
        }),
        sequence: 0,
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

fn failed(attempt: u32, kind: TitleFailureKind) -> TitleFailed {
    TitleFailed {
        retitle: String::new(),
        reason: "run-application-empty-answer".to_string(),
        attempt,
        kind,
        inputs: "agent=a".to_string(),
    }
}

fn sent(event: TitleFailed) -> Vec<(Uuid, SchedulerCommand)> {
    let commands: Option<Commands<SchedulerAggregate>> = ArmsTitleRetry
        .on_event(&pack_message(&event), &ctx(1000))
        .expect("the policy never fails");
    commands
        .map(|c| {
            c.orders()
                .iter()
                .map(|(root, any)| (root.clone(), SchedulerCommand::from_any(any).unwrap()))
                .collect()
        })
        .unwrap_or_default()
}

fn arm(attempt_after: u32, seconds: i64) -> Vec<(Uuid, SchedulerCommand)> {
    let target = Stream {
        domain: SESSION_DOMAIN.to_string(),
        root: ROOT.to_vec(),
        edition: None,
    };
    vec![(
        stream_for(&target),
        SchedulerCommand::ArmAlarm(ArmAlarm {
            target,
            alarm_id: title_retry_alarm(&ROOT, attempt_after),
            at: Timestamp { seconds, nanos: 5 },
        }),
    )]
}

/// The title retry backoff waits 60s then 600s and is spent after the second
/// retry, and each alarm id names the session and the attempt it arms.
#[test]
fn the_backoff_grows_and_is_spent_after_the_last_attempt() {
    assert_eq!(
        [0, 1, 2, 3, 4].map(title_backoff_seconds),
        [None, Some(60), Some(600), None, None]
    );
    assert_eq!(
        title_retry_alarm(&ROOT, 1),
        "title-retry:07070707-0707-0707-0707-070707070707:2"
    );
}

/// A retryable titler failure arms an alarm for the next attempt at the
/// failure's recorded instant plus that attempt's backoff.
#[test]
fn a_retryable_failure_arms_the_next_attempt_at_its_recording_plus_its_backoff() {
    assert_eq!(sent(failed(1, TitleFailureKind::Retryable)), arm(1, 1060));
    assert_eq!(sent(failed(2, TitleFailureKind::Retryable)), arm(2, 1600));
}

/// A failure past the last attempt, or one that needs a change before another
/// try, arms no retry.
#[test]
fn a_spent_or_needs_change_failure_arms_nothing() {
    assert!(sent(failed(3, TitleFailureKind::Retryable)).is_empty());
    assert!(sent(failed(1, TitleFailureKind::NeedsChange)).is_empty());
}

fn session_failed_once(kind: TitleFailureKind) -> (Session, Timestamp) {
    let mut session = Session::minted();
    session.fact(
        RecordTitleFailed {
            retitle: String::new(),
            reason: "x".to_string(),
            attempt: 1,
            kind,
            inputs: String::new(),
        },
        "title-failed:s::1",
    );
    let at = title_retry_at(session.state().title_failed_at.unwrap(), 1).unwrap_or_default();
    (session, at)
}

/// When the retry alarm is reached the session records the next title attempt
/// as due.
#[test]
fn the_alarm_reached_makes_the_next_attempt_owed_and_records_it() {
    let (mut session, at) = session_failed_once(TitleFailureKind::Retryable);
    let reached = RecordAlarmReached {
        alarm_id: title_retry_alarm(&ROOT, 1),
        at,
    };
    let recorded = session.fact(reached, "alarm:s:1");
    assert_eq!(
        recorded,
        vec![SessionEvent::TitleRetryDue(crate::TitleRetryDue {
            attempt: 2
        })]
    );
}

/// An alarm for a different instant, or for a failure that schedules no retry,
/// records nothing, so a stale alarm cannot start a titler.
#[test]
fn an_alarm_for_another_instant_or_a_failure_no_retry_follows_records_nothing() {
    let (mut session, at) = session_failed_once(TitleFailureKind::Retryable);
    let stale = RecordAlarmReached {
        alarm_id: title_retry_alarm(&ROOT, 1),
        at: Timestamp {
            seconds: at.seconds + 1,
            nanos: at.nanos,
        },
    };
    assert!(session.fact(stale, "alarm:s:stale").is_empty());
    let (mut session, at) = session_failed_once(TitleFailureKind::NeedsChange);
    let reached = RecordAlarmReached {
        alarm_id: title_retry_alarm(&ROOT, 1),
        at,
    };
    assert!(session.fact(reached, "alarm:s:nc").is_empty());
}
