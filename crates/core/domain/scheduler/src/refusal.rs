//! A rejection as a typed refusal, and back.
//!
//! The rules raise a [`SchedulerRejection`]: a stable code, args and English,
//! which the edge prints. On the wire a command refuses with a typed refusal
//! MESSAGE of the protos (`proto/io/angzarr/scheduler/v1`), one per rejection,
//! listed in the `refuses` of the commands that raise it. A handler refuses with
//! the message (`Failed::rejected`), and `TryFrom<&TypedRefusal>` turns it back
//! for the application, keyed by the refusal's TYPE and by nothing else.

use angzarr_embedded::markup::TypedRefusal;

use crate::{AlarmIdEmpty, SchedulerRejection, TargetMismatch};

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
