//! The scheduler's delivery policies: what a firing owes the consumer of its target's domain.

use angzarr_embedded::markup::PolicyContext;
use angzarr_embedded::v1::{Cover, EventRef, Sequence, Uuid};
use angzarr_embedded::Timestamp;
use runs::{
    ask_expiry_alarm, RecordAskAlarmReached, RecordLeaseAlarmReached, LEASE_ALARM_PREFIX,
    RUN_DOMAIN,
};
use scheduler::{AlarmFired, Stream};
use scheduler_fixture::{RecordDeadlineAlarmReached, DEADLINE_ALARM, DUMMY_DOMAIN};
use sessions::{title_retry_alarm, RecordTitleAlarmReached, SESSION_DOMAIN};

use super::{DummyDelivery, RunsAskDelivery, RunsLeaseDelivery, SessionsTitleDelivery};
use crate::domain::{
    SchedulerDummyDeliveryPolicy as _, SchedulerRunsAskDeliveryPolicy as _,
    SchedulerRunsLeaseDeliveryPolicy as _, SchedulerSessionsTitleDeliveryPolicy as _,
};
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

/// A fired titler-retry alarm for a session becomes `RecordTitleAlarmReached` on the
/// session's root.
#[test]
fn a_session_title_alarm_is_delivered_to_its_session_as_its_fact() {
    let alarm = title_retry_alarm(&[5; 16], 1);
    let outputs = SessionsTitleDelivery
        .alarm_fired(&fired(SESSION_DOMAIN, vec![5; 16], &alarm), &ctx())
        .unwrap();
    // The fact reaches the session as its own message, with the alarm and the instant armed.
    assert_eq!(
        sent(outputs),
        [(
            Uuid::from_bytes([5; 16]),
            pack_message(&RecordTitleAlarmReached {
                alarm_id: alarm,
                at: at(),
            })
        )]
    );
}

/// A firing aimed at another domain, or an alarm of another kind, is not delivered, so a
/// consumer hears only its own alarms.
#[test]
fn a_firing_of_another_domain_or_kind_is_delivered_to_none() {
    let title = title_retry_alarm(&[5; 16], 1);
    let ask = ask_expiry_alarm(&[5; 16], "r");
    let lease = format!("{LEASE_ALARM_PREFIX}x");
    let none = |domain: &str, alarm: &str| {
        let fired = fired(domain, vec![5; 16], alarm);
        [
            sent(SessionsTitleDelivery.alarm_fired(&fired, &ctx()).unwrap()).len(),
            sent(RunsAskDelivery.alarm_fired(&fired, &ctx()).unwrap()).len(),
            sent(RunsLeaseDelivery.alarm_fired(&fired, &ctx()).unwrap()).len(),
            sent(DummyDelivery.alarm_fired(&fired, &ctx()).unwrap()).len(),
        ]
    };
    assert_eq!(none("approval", &title), [0, 0, 0, 0], "a stranger domain");
    assert_eq!(
        none(SESSION_DOMAIN, &ask),
        [0, 0, 0, 0],
        "an ask alarm on a session"
    );
    assert_eq!(
        none(RUN_DOMAIN, &title),
        [0, 0, 0, 0],
        "a title alarm on a run"
    );
    // Each kind reaches its own consumer alone.
    assert_eq!(none(SESSION_DOMAIN, &title), [1, 0, 0, 0]);
    assert_eq!(none(RUN_DOMAIN, &ask), [0, 1, 0, 0]);
    assert_eq!(none(RUN_DOMAIN, &lease), [0, 0, 1, 0]);
    assert_eq!(none(DUMMY_DOMAIN, DEADLINE_ALARM), [0, 0, 0, 1]);
}

/// An ask's alarm and a lease's alarm of an earlier store each reach their run as the fact of
/// their own consumer.
#[test]
fn the_runs_alarms_are_delivered_as_the_asks_and_the_leases_own_fact() {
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
    let lease = format!("{LEASE_ALARM_PREFIX}x");
    let delivered = sent(
        RunsLeaseDelivery
            .alarm_fired(&fired(RUN_DOMAIN, vec![5; 16], &lease), &ctx())
            .unwrap(),
    );
    assert_eq!(
        delivered,
        [(
            Uuid::from_bytes([5; 16]),
            pack_message(&RecordLeaseAlarmReached {
                alarm_id: lease,
                at: at()
            })
        )]
    );
}

/// The dummy's deadline alarm reaches it as its own fact.
#[test]
fn the_dummys_deadline_is_delivered_as_its_fact() {
    let delivered = sent(
        DummyDelivery
            .alarm_fired(&fired(DUMMY_DOMAIN, vec![5; 16], DEADLINE_ALARM), &ctx())
            .unwrap(),
    );
    assert_eq!(
        delivered,
        [(
            Uuid::from_bytes([5; 16]),
            pack_message(&RecordDeadlineAlarmReached {
                alarm_id: DEADLINE_ALARM.to_string(),
                at: at()
            })
        )]
    );
}

/// A firing whose target root is not a UUID delivers nothing instead of failing.
#[test]
fn a_firing_to_a_root_that_is_not_a_uuid_delivers_nothing() {
    let alarm = title_retry_alarm(&[5; 16], 1);
    let outputs = SessionsTitleDelivery
        .alarm_fired(&fired(SESSION_DOMAIN, vec![5; 3], &alarm), &ctx())
        .unwrap();
    assert!(sent(outputs).is_empty());
}
