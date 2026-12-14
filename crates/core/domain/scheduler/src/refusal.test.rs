//! A rejection and its typed refusal, both ways.

use angzarr_embedded::markup::TypedRefusal;

use super::*;
use crate::{CancelAlarm, SchedulerRejection};

fn table() -> Vec<(TypedRefusal, SchedulerRejection)> {
    vec![
        (
            TypedRefusal::of(&AlarmIdEmpty {}),
            SchedulerRejection::AlarmIdEmpty,
        ),
        (
            TypedRefusal::of(&TargetMismatch {
                stream: "scheduler/s".to_string(),
                target: "toy/t".to_string(),
            }),
            SchedulerRejection::TargetMismatch {
                stream: "scheduler/s".to_string(),
                target: "toy/t".to_string(),
            },
        ),
    ]
}

/// Each typed refusal message converts back to its rejection variant.
#[test]
fn every_refusal_reads_back_as_its_rejection_by_its_type() {
    for (refusal, rejection) in table() {
        assert_eq!(SchedulerRejection::try_from(&refusal), Ok(rejection));
    }
}

/// A message belonging to another type is reported as not ours rather than misread as a
/// refusal.
#[test]
fn a_message_that_is_no_refusal_of_ours_is_none_of_ours() {
    let other = TypedRefusal::of(&CancelAlarm {
        alarm_id: "a".to_string(),
    });
    assert_eq!(SchedulerRejection::try_from(&other), Err(NotOurs));
}
