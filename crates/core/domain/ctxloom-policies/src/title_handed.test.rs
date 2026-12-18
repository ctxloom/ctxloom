//! A handed titler launch's alarm through the policies: the launch handed arms its alarm on
//! the session's scheduler stream, the run enqueued for the attempt cancels it, and a firing
//! before that records the attempt as a failed one.

use angzarr_embedded::markup::{pack_message, PolicyContext};
use angzarr_embedded::v1::{Cover, EventRef, Sequence, Uuid};
use angzarr_embedded::Timestamp;
use runs::{LaunchSpec, RunEnqueued, TitlePurpose, RUN_DOMAIN};
use scheduler::{stream_for, AlarmFired, ArmAlarm, CancelAlarm, SchedulerCommand, Stream};
use sessions::{
    title_handed_alarm, title_handed_at, OneShotHanded, RecordTitleFailed, TitleFailureKind,
    SESSION_DOMAIN, TITLE_LAUNCH_LOST,
};

use super::{SessionsTitleHandedDelivery, TitleHanded};
use crate::domain::{SchedulerSessionsTitleHandedDeliveryPolicy as _, TitleHandedPolicy as _};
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

/// A launch handed arms its alarm on its session's scheduler stream, due its time after the
/// hand-off was recorded.
#[test]
fn a_launch_handed_arms_its_alarm_on_the_sessions_scheduler_stream() {
    let handed = OneShotHanded {
        retitle: "again".to_string(),
        attempt: 2,
    };
    let outputs = TitleHanded
        .one_shot_handed(&handed, &ctx(SESSION_DOMAIN, ROOT, 1000))
        .unwrap();
    assert_eq!(
        sent_as::<SchedulerCommand, _>(outputs),
        vec![(
            stream_for(&session_stream()),
            SchedulerCommand::ArmAlarm(ArmAlarm {
                target: session_stream(),
                alarm_id: title_handed_alarm(&ROOT, "again", 2),
                at: title_handed_at(Timestamp {
                    seconds: 1000,
                    nanos: 0
                }),
            })
        )]
    );
}

fn titler_run(session: &str, retitle: &str, attempt: u32) -> RunEnqueued {
    enqueued(Some(LaunchSpec {
        title: Some(TitlePurpose {
            session: session.to_string(),
            project_id: "calm-otter".to_string(),
            retitle: retitle.to_string(),
            attempt,
            inputs: String::new(),
        }),
        ..LaunchSpec::default()
    }))
}

/// A run enqueued with `spec`.
fn enqueued(spec: Option<LaunchSpec>) -> RunEnqueued {
    RunEnqueued {
        face: None,
        session: uuid::Uuid::from_bytes(ROOT).to_string(),
        incarnation: 1,
        mode: runs::RunMode::OneShot,
        grant: None,
        spec,
        harp: String::new(),
        owner: None,
        engine: String::new(),
        location: None,
    }
}

/// The run enqueued for the attempt cancels its alarm, on the titled session's scheduler
/// stream, whatever run stream the event is on.
#[test]
fn the_titler_run_enqueued_cancels_the_alarm_of_its_attempt() {
    let session = uuid::Uuid::from_bytes(ROOT);
    let outputs = TitleHanded
        .run_enqueued(
            &titler_run(&session.to_string(), "again", 2),
            &ctx(RUN_DOMAIN, [9; 16], 1010),
        )
        .unwrap();
    assert_eq!(
        sent_as::<SchedulerCommand, _>(outputs),
        vec![(
            stream_for(&session_stream()),
            SchedulerCommand::CancelAlarm(CancelAlarm {
                alarm_id: title_handed_alarm(&ROOT, "again", 2),
            })
        )]
    );
}

/// A run that is no titler's, and a titler's naming no session id, claim nothing.
#[test]
fn a_run_that_is_no_titlers_cancels_nothing() {
    let plain = enqueued(None);
    let outputs = TitleHanded
        .run_enqueued(&plain, &ctx(RUN_DOMAIN, [9; 16], 1010))
        .unwrap();
    assert!(sent_as::<SchedulerCommand, _>(outputs).is_empty());
    let outputs = TitleHanded
        .run_enqueued(
            &titler_run("not a uuid", "", 1),
            &ctx(RUN_DOMAIN, [9; 16], 1010),
        )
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

/// A fired alarm records the attempt it was armed for as failed, retryable and coded: the
/// retry's own alarm gives the attempt after it.
#[test]
fn a_fired_alarm_records_its_attempt_as_a_lost_launch() {
    let delivered = sent(
        SessionsTitleHandedDelivery
            .alarm_fired(
                &fired(
                    SESSION_DOMAIN,
                    ROOT.to_vec(),
                    &title_handed_alarm(&ROOT, "again", 2),
                ),
                &ctx("scheduler", [2; 16], 0),
            )
            .unwrap(),
    );
    assert_eq!(
        delivered,
        [(
            Uuid::from_bytes(ROOT),
            pack_message(&RecordTitleFailed {
                retitle: "again".to_string(),
                reason: TITLE_LAUNCH_LOST.to_string(),
                attempt: 2,
                kind: TitleFailureKind::Retryable,
                inputs: String::new(),
            })
        )]
    );
}

/// An alarm of another kind, a firing aimed at another domain, a malformed alarm and a root
/// that is no UUID are delivered to none.
#[test]
fn a_firing_that_is_not_a_handed_title_on_a_session_is_delivered_to_none() {
    let delivered = |fired: AlarmFired| {
        sent(
            SessionsTitleHandedDelivery
                .alarm_fired(&fired, &ctx("scheduler", [2; 16], 0))
                .unwrap(),
        )
        .len()
    };
    let retry = sessions::title_retry_alarm(&ROOT, 1);
    assert_eq!(delivered(fired(SESSION_DOMAIN, ROOT.to_vec(), &retry)), 0);
    let handed = title_handed_alarm(&ROOT, "", 1);
    assert_eq!(delivered(fired(RUN_DOMAIN, ROOT.to_vec(), &handed)), 0);
    assert_eq!(delivered(fired(SESSION_DOMAIN, vec![7; 3], &handed)), 0);
    let bad = format!("{}nothing", sessions::TITLE_HANDED_ALARM_PREFIX);
    assert_eq!(delivered(fired(SESSION_DOMAIN, ROOT.to_vec(), &bad)), 0);
}
