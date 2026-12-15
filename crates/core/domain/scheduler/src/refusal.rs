//! A rejection as a typed refusal, and back.
//!
//! The rules raise a [`SchedulerRejection`]: a stable code, args and English,
//! which the edge prints. On the wire a command refuses with a typed refusal
//! MESSAGE of the protos (`proto/io/angzarr/scheduler/v1`), one per rejection,
//! listed in the `refuses` of the commands that raise it. A handler refuses with
//! the message (`Failed::rejected`), and `TryFrom<&TypedRefusal>` turns it back
//! for the application, keyed by the refusal's TYPE and by nothing else.

use angzarr_embedded::markup::{Failed, TypedRefusal};

use crate::{AlarmIdEmpty, ArmAlarmRefuses, SchedulerRejection, TargetMismatch};

/// What an arming fails with for `rejection`: the typed refusal message of the variant, one of
/// the command's `refuses` choices. Its gRPC status is its message's declared one, read by
/// type (`Refusal::REFUSAL_STATUS`).
pub(crate) fn refused(rejection: SchedulerRejection) -> Failed<ArmAlarmRefuses> {
    match rejection {
        SchedulerRejection::AlarmIdEmpty => Failed::rejected(AlarmIdEmpty {}),
        SchedulerRejection::TargetMismatch { stream, target } => {
            Failed::rejected(TargetMismatch { stream, target })
        }
    }
}

/// A typed refusal that is none of this domain's (no message of the person
/// reaches: the caller reports the refusal as the runtime made it).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NotOurs;

/// The rejection a scheduler command's typed refusal is, by its type.
impl TryFrom<&TypedRefusal> for SchedulerRejection {
    type Error = NotOurs;

    fn try_from(refusal: &TypedRefusal) -> Result<Self, NotOurs> {
        if refusal.object::<AlarmIdEmpty>().is_some() {
            return Ok(SchedulerRejection::AlarmIdEmpty);
        }
        if let Some(TargetMismatch { stream, target }) = refusal.object() {
            return Ok(SchedulerRejection::TargetMismatch { stream, target });
        }
        Err(NotOurs)
    }
}

#[cfg(test)]
#[path = "refusal.test.rs"]
mod tests;
