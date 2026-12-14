//! The titler's backoff policy: a retryable failure arms its retry alarm on the session's
//! scheduler stream, and anything else arms nothing. The decision itself is
//! `sessions::ArmsTitleRetry`'s, tested there.

use angzarr_embedded::markup::PolicyContext;
use angzarr_embedded::v1::{Cover, EventRef, Sequence, Uuid};
use angzarr_embedded::Timestamp;
use scheduler::{stream_for, ArmAlarm, SchedulerCommand, Stream};
use sessions::{title_retry_alarm, title_retry_at, TitleFailed, TitleFailureKind, SESSION_DOMAIN};

use super::ArmsTitleRetryOnFailure;
use crate::domain::ArmsTitleRetryPolicy as _;
use crate::testing::sent_as;

const ROOT: [u8; 16] = [7; 16];

fn failed(attempt: u32, kind: TitleFailureKind) -> TitleFailed {
    TitleFailed {
        retitle: String::new(),
        reason: "run-application-empty-answer".to_string(),
        attempt,
        kind,
        inputs: "agent=a".to_string(),
    }
}

fn ctx(recorded: i64) -> PolicyContext {
    PolicyContext::new(
        EventRef {
            stream: Some(Cover {
                aggregate: SESSION_DOMAIN.to_string(),
                root: Some(Uuid::from_bytes(ROOT)),
                edition: None,
            }),
            sequence: Some(Sequence::at(0)),
        },
        Uuid::from_bytes([1; 16]),
        Timestamp {
            seconds: recorded,
            nanos: 0,
        },
    )
}

/// A retryable failure arms the next attempt's alarm on the session's scheduler stream, at
/// the failure's recorded time plus its backoff.
#[test]
fn a_retryable_failure_arms_its_retry_on_the_sessions_scheduler_stream() {
    let target = Stream {
        domain: SESSION_DOMAIN.to_string(),
        root: ROOT.to_vec(),
        edition: None,
    };
    let at = title_retry_at(
        Timestamp {
            seconds: 1000,
            nanos: 0,
        },
        1,
    )
    .unwrap();
    let outputs = ArmsTitleRetryOnFailure
        .title_failed(&failed(1, TitleFailureKind::Retryable), &ctx(1000))
        .unwrap();
    assert_eq!(
        sent_as::<SchedulerCommand, _>(outputs),
        vec![(
            stream_for(&target),
            SchedulerCommand::ArmAlarm(ArmAlarm {
                target,
                alarm_id: title_retry_alarm(&ROOT, 1),
                at,
            })
        )]
    );
}

/// A failure that needs a change, or whose attempts are spent, arms nothing.
#[test]
fn a_failure_no_retry_follows_arms_nothing() {
    for event in [
        failed(1, TitleFailureKind::NeedsChange),
        failed(3, TitleFailureKind::Retryable),
    ] {
        let outputs = ArmsTitleRetryOnFailure
            .title_failed(&event, &ctx(1000))
            .unwrap();
        assert!(sent_as::<SchedulerCommand, _>(outputs).is_empty());
    }
}
