//! The owed incarnation's lease through the policies: an incarnation owed arms its alarm on
//! the session's scheduler stream, the run's lease taken cancels it, and a firing before that
//! ends the incarnation `orphaned`.

use angzarr_embedded::markup::{pack_message, PolicyContext};
use angzarr_embedded::v1::{Cover, EventRef, Sequence, Uuid};
use angzarr_embedded::Timestamp;
use runs::{LeaseTaken, RUN_DOMAIN};
use scheduler::{stream_for, AlarmFired, ArmAlarm, CancelAlarm, SchedulerCommand, Stream};
use sessions::{
    owed_lease_alarm, owed_lease_at, IncarnationOwed, RecordIncarnationEnded, CAUSE_ORPHANED,
    SESSION_DOMAIN,
};

use super::{OwedLease, SessionsOwedDelivery};
use crate::domain::{OwedLeasePolicy as _, SchedulerSessionsOwedDeliveryPolicy as _};
use crate::testing::{sent, sent_as};

const ROOT: [u8; 16] = [7; 16];

fn ctx(domain: &str, root: [u8; 16], recorded: i64) -> PolicyContext {
    PolicyContext::new(
        EventRef {
            stream: Some(Cover {
                aggregate: domain.to_string(),
                root: Some(Uuid::from_bytes(root)),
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

fn session_stream() -> Stream {
    Stream {
        domain: SESSION_DOMAIN.to_string(),
        root: ROOT.to_vec(),
        edition: None,
    }
}

fn owed(incarnation: u32) -> IncarnationOwed {
    IncarnationOwed {
        incarnation,
        reason: "first".to_string(),
        runtime: String::new(),
    }
}

/// An incarnation owed arms its lease's alarm on its session's scheduler stream, due the lease
/// after the owing was recorded.
#[test]
fn an_incarnation_owed_arms_its_lease_on_the_sessions_scheduler_stream() {
    let outputs = OwedLease
        .incarnation_owed(&owed(2), &ctx(SESSION_DOMAIN, ROOT, 1000))
        .unwrap();
    assert_eq!(
        sent_as::<SchedulerCommand, _>(outputs),
        vec![(
            stream_for(&session_stream()),
            SchedulerCommand::ArmAlarm(ArmAlarm {
                target: session_stream(),
                alarm_id: owed_lease_alarm(&ROOT, 2),
                at: owed_lease_at(Timestamp {
                    seconds: 1000,
                    nanos: 0
                }),
            })
        )]
    );
}

fn taken(session: &uuid::Uuid, incarnation: u32) -> LeaseTaken {
    LeaseTaken {
        holder: "runner:r".to_string(),
        ttl_seconds: 60,
        session: session.to_string(),
        incarnation,
    }
}

/// The run's lease taken cancels the alarm of the incarnation its run is for, on that
/// session's scheduler stream, whatever run stream the event is on.
#[test]
fn the_lease_taken_cancels_the_alarm_of_its_incarnation() {
    let session = uuid::Uuid::from_bytes(ROOT);
    let outputs = OwedLease
        .lease_taken(&taken(&session, 2), &ctx(RUN_DOMAIN, [9; 16], 1010))
        .unwrap();
    assert_eq!(
        sent_as::<SchedulerCommand, _>(outputs),
        vec![(
            stream_for(&session_stream()),
            SchedulerCommand::CancelAlarm(CancelAlarm {
                alarm_id: owed_lease_alarm(&ROOT, 2),
            })
        )]
    );
}

/// A lease that names no session (its run was enqueued without one) claims nothing.
#[test]
fn a_lease_naming_no_session_cancels_nothing() {
    let mut event = taken(&uuid::Uuid::from_bytes(ROOT), 1);
    event.session = "not a uuid".to_string();
    let outputs = OwedLease
        .lease_taken(&event, &ctx(RUN_DOMAIN, [9; 16], 1010))
        .unwrap();
    assert!(sent_as::<SchedulerCommand, _>(outputs).is_empty());
}

fn fired(domain: &str, root: Vec<u8>, alarm_id: &str) -> AlarmFired {
    AlarmFired {
        target: Stream {
            domain: domain.to_string(),
            root,
            edition: None,
        },
        alarm_id: alarm_id.to_string(),
        at: Timestamp::default(),
    }
}

/// A fired owed lease ends the incarnation it was armed for, orphaned, on its session.
#[test]
fn a_fired_lease_ends_its_incarnation_orphaned() {
    let delivered = sent(
        SessionsOwedDelivery
            .alarm_fired(
                &fired(SESSION_DOMAIN, ROOT.to_vec(), &owed_lease_alarm(&ROOT, 3)),
                &ctx("scheduler", [2; 16], 0),
            )
            .unwrap(),
    );
    assert_eq!(
        delivered,
        [(
            Uuid::from_bytes(ROOT),
            pack_message(&RecordIncarnationEnded {
                incarnation: 3,
                cause: CAUSE_ORPHANED.to_string(),
                unfinished: Vec::new(),
                unfinished_messages: Vec::new(),
                failure: None,
            })
        )]
    );
}

/// An alarm of another kind, a firing aimed at another domain, a malformed alarm and a root
/// that is no UUID are delivered to none.
#[test]
fn a_firing_that_is_not_an_owed_lease_on_a_session_is_delivered_to_none() {
    let delivered = |fired: AlarmFired| {
        sent(
            SessionsOwedDelivery
                .alarm_fired(&fired, &ctx("scheduler", [2; 16], 0))
                .unwrap(),
        )
        .len()
    };
    let title = sessions::title_retry_alarm(&ROOT, 1);
    assert_eq!(delivered(fired(SESSION_DOMAIN, ROOT.to_vec(), &title)), 0);
    let lease = owed_lease_alarm(&ROOT, 1);
    assert_eq!(delivered(fired(RUN_DOMAIN, ROOT.to_vec(), &lease)), 0);
    assert_eq!(delivered(fired(SESSION_DOMAIN, vec![7; 3], &lease)), 0);
    let bad = format!("{}nothing", sessions::OWED_LEASE_ALARM_PREFIX);
    assert_eq!(delivered(fired(SESSION_DOMAIN, ROOT.to_vec(), &bad)), 0);
}
