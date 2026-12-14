//! The dummy's delivery policy: what a firing owes the dummy.

use angzarr_embedded::markup::{pack_message, PolicyContext};
use angzarr_embedded::v1::{Cover, EventRef, Sequence, Uuid};
use angzarr_embedded::Timestamp;
use scheduler::{AlarmFired, Stream};
use scheduler_fixture::{RecordDeadlineAlarmReached, DEADLINE_ALARM, DUMMY_DOMAIN};

use super::DummyDelivery;
use crate::domain::SchedulerDummyDeliveryPolicy as _;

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

/// What the policy sends for `fired`: each output's root and packed message.
fn sent(fired: &AlarmFired) -> Vec<(Uuid, angzarr_embedded::Any)> {
    DummyDelivery
        .alarm_fired(fired, &ctx())
        .unwrap()
        .into_outputs()
        .unwrap()
        .into_iter()
        .map(|output| {
            let body = output.body.unwrap();
            let any = match body {
                angzarr_embedded::angzarr_router::cpb::output::Body::Command(any)
                | angzarr_embedded::angzarr_router::cpb::output::Body::Fact(any) => any,
            };
            (output.root.unwrap(), any)
        })
        .collect()
}

/// The dummy's deadline alarm reaches it as its own fact, on its root.
#[test]
fn the_dummys_deadline_is_delivered_as_its_fact() {
    assert_eq!(
        sent(&fired(DUMMY_DOMAIN, vec![5; 16], DEADLINE_ALARM)),
        [(
            Uuid::from_bytes([5; 16]),
            pack_message(&RecordDeadlineAlarmReached {
                alarm_id: DEADLINE_ALARM.to_string(),
                at: at()
            })
        )]
    );
}

/// A firing aimed at another domain, an alarm of another id, or a root that is no UUID is
/// delivered to none.
#[test]
fn a_firing_that_is_not_the_dummys_is_delivered_to_none() {
    assert!(sent(&fired("approval", vec![5; 16], DEADLINE_ALARM)).is_empty());
    assert!(sent(&fired(DUMMY_DOMAIN, vec![5; 16], "other")).is_empty());
    assert!(sent(&fired(DUMMY_DOMAIN, vec![5; 3], DEADLINE_ALARM)).is_empty());
}
