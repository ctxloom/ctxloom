//! The scheduler's delivery policy: what a firing owes the consumer of its target's domain.

use angzarr_embedded::markup::PolicyContext;
use angzarr_embedded::v1::{Cover, EventRef, Sequence, Uuid};
use angzarr_embedded::Timestamp;
use runs::{ask_expiry_alarm, RecordAskAlarmReached, RUN_DOMAIN};
use scheduler::{AlarmFired, Stream};
use sessions::{title_retry_alarm, SESSION_DOMAIN};

use super::RunsAskDelivery;
use crate::domain::SchedulerRunsAskDeliveryPolicy as _;
use crate::testing::sent;
use angzarr_embedded::markup::pack_message;

fn at() -> Timestamp {
    Timestamp {
        seconds: 9,
        nanos: 1,
    }
}

fn ctx() -> PolicyContext {
    PolicyContext::new(
        EventRef {
            stream: Some(Cover {
                aggregate: "scheduler".to_string(),
                root: Some(Uuid::from_bytes([2; 16])),
                edition: None,
            }),
            sequence: Some(Sequence::at(0)),
        },
        Uuid::from_bytes([1; 16]),
        Timestamp::default(),
    )
}

fn fired(domain: &str, root: Vec<u8>, alarm_id: &str) -> AlarmFired {
    AlarmFired {
        target: Stream {
            domain: domain.to_string(),
            root,
            edition: None,
        },
        alarm_id: alarm_id.to_string(),
        at: at(),
    }
}

/// A firing aimed at another domain, or an alarm of another kind, is not delivered, so a
/// consumer hears only its own alarms.
#[test]
fn a_firing_of_another_domain_or_kind_is_delivered_to_none() {
    let title = title_retry_alarm(&[5; 16], 1);
    let ask = ask_expiry_alarm(&[5; 16], "r");
    let delivered = |domain: &str, alarm: &str| {
        let fired = fired(domain, vec![5; 16], alarm);
        sent(RunsAskDelivery.alarm_fired(&fired, &ctx()).unwrap()).len()
    };
    assert_eq!(delivered("approval", &ask), 0, "a stranger domain");
    assert_eq!(
        delivered(SESSION_DOMAIN, &ask),
        0,
        "an ask alarm on a session"
    );
    assert_eq!(delivered(RUN_DOMAIN, &title), 0, "a title alarm on a run");
    assert_eq!(delivered(RUN_DOMAIN, &ask), 1);
}

/// An ask's alarm reaches its run as the ask consumer's own fact.
#[test]
fn the_runs_ask_alarm_is_delivered_as_the_asks_own_fact() {
    let ask = ask_expiry_alarm(&[5; 16], "r");
    let delivered = sent(
        RunsAskDelivery
            .alarm_fired(&fired(RUN_DOMAIN, vec![5; 16], &ask), &ctx())
            .unwrap(),
    );
    assert_eq!(
        delivered,
        [(
            Uuid::from_bytes([5; 16]),
            pack_message(&RecordAskAlarmReached {
                alarm_id: ask,
                at: at()
            })
        )]
    );
}

/// A firing whose target root is not a UUID delivers nothing instead of failing.
#[test]
fn a_firing_to_a_root_that_is_not_a_uuid_delivers_nothing() {
    let ask = ask_expiry_alarm(&[5; 16], "r");
    let outputs = RunsAskDelivery
        .alarm_fired(&fired(RUN_DOMAIN, vec![5; 3], &ask), &ctx())
        .unwrap();
    assert!(sent(outputs).is_empty());
}
