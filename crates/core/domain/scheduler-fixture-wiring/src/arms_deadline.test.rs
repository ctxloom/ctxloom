//! The dummy's arming policy: a deadline set arms the alarm on the dummy's scheduler stream,
//! its close cancels it.

use angzarr_embedded::markup::PolicyContext;
use angzarr_embedded::v1::{Cover, EventRef, Sequence, Uuid};
use angzarr_embedded::{Payload as _, Timestamp};
use scheduler::{stream_for, ArmAlarm, CancelAlarm, SchedulerCommand, Stream};
use scheduler_fixture::{DeadlineSet, DummyClosed, DEADLINE_ALARM, DUMMY_DOMAIN};

use super::ArmsDeadline;
use crate::domain::ArmsDeadlinePolicy as _;

const ROOT: [u8; 16] = [9; 16];

fn ctx() -> PolicyContext {
    PolicyContext::new(
        EventRef {
            stream: Some(Cover {
                aggregate: DUMMY_DOMAIN.to_string(),
                root: Some(Uuid::from_bytes(ROOT)),
                edition: None,
            }),
            sequence: Some(Sequence::at(0)),
        },
        Uuid::from_bytes([1; 16]),
        Timestamp::default(),
    )
}

fn target() -> Stream {
    Stream {
        domain: DUMMY_DOMAIN.to_string(),
        root: ROOT.to_vec(),
        edition: None,
    }
}

fn commands<M>(outputs: angzarr_embedded::markup::Outputs<M>) -> Vec<(Uuid, SchedulerCommand)> {
    outputs
        .into_outputs()
        .unwrap()
        .into_iter()
        .map(|output| {
            let any = match output.body.unwrap() {
                angzarr_embedded::angzarr_router::cpb::output::Body::Command(any)
                | angzarr_embedded::angzarr_router::cpb::output::Body::Fact(any) => any,
            };
            (
                output.root.unwrap(),
                SchedulerCommand::from_any(&any).unwrap(),
            )
        })
        .collect()
}

/// A deadline set arms the dummy's alarm at the deadline, on the scheduler stream of the dummy.
#[test]
fn a_deadline_arms_the_alarm_on_the_dummys_scheduler_stream() {
    let deadline = Timestamp {
        seconds: 100,
        nanos: 0,
    };
    let outputs = ArmsDeadline
        .deadline_set(&DeadlineSet { deadline }, &ctx())
        .unwrap();
    assert_eq!(
        commands(outputs),
        [(
            stream_for(&target()),
            SchedulerCommand::ArmAlarm(ArmAlarm {
                target: target(),
                alarm_id: DEADLINE_ALARM.to_string(),
                at: deadline,
            })
        )]
    );
}

/// The dummy's close cancels the alarm.
#[test]
fn a_close_cancels_the_alarm() {
    let outputs = ArmsDeadline.dummy_closed(&DummyClosed {}, &ctx()).unwrap();
    assert_eq!(
        commands(outputs),
        [(
            stream_for(&target()),
            SchedulerCommand::CancelAlarm(CancelAlarm {
                alarm_id: DEADLINE_ALARM.to_string(),
            })
        )]
    );
}

/// Both policies register on a registry together, through the generated registration.
#[test]
fn both_policies_register() {
    let mut registry = angzarr_embedded::Registry::new();
    scheduler::register_scheduler(&mut registry, scheduler::SchedulerAggregate::default).unwrap();
    scheduler_fixture::register_dummy(&mut registry, scheduler_fixture::DummyAggregate::default)
        .unwrap();
    crate::register(&mut registry).unwrap();
    let names: Vec<String> = registry
        .catalog()
        .policy_names()
        .map(str::to_string)
        .collect();
    assert!(
        names.contains(&"policy-arms-deadline".to_string()),
        "{names:?}"
    );
    assert!(
        names.contains(&"policy-scheduler-dummy-delivery".to_string()),
        "{names:?}"
    );
}
