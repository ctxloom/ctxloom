//! The internal-close policy: a distill session closes once its answer is
//! written (`DistillWritten`), so no internal session outlives its work.
//!
//! The close is keyed by the kernel from this policy's `NAME` and the event, so
//! a redelivery closes nothing twice, and a session already closed refuses
//! nothing the run depends on. A titler's session is not closed here: it idles
//! between attempts and closes with its target (the close cascade).

use angzarr_embedded::markup::{Outputs, Refused};
use angzarr_embedded::v1::Uuid;
use runs::DistillWritten;
use sessions::{parse_id, CloseSession, SessionRoot};

use crate::bugs::REFUSAL_UNANSWERED;
use crate::domain::{
    AggregateRoot, Bug, InternalClosePolicy, InternalClosePolicyCommand,
    InternalClosePolicyRefusal, InternalClosePolicyRefusalSends, InternalClosePolicySends,
    PolicyContext,
};

/// The cause an internal session's close records.
pub const DISTILLED: &str = "distilled";

/// `DistillWritten` on a distill run → `CloseSession` on the distill session.
#[derive(Clone, Debug, Default)]
pub struct InternalClose;

impl InternalClosePolicy for InternalClose {
    fn distill_written(
        &self,
        written: &DistillWritten,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<InternalClosePolicySends>, Bug> {
        Ok(match close_for(written) {
            Some((to, close)) => Outputs::new().send_to(SessionRoot::of(to), close),
            None => Outputs::new(),
        })
    }

    fn refused(
        &self,
        _command: InternalClosePolicyCommand,
        refusal: InternalClosePolicyRefusal,
        _ctx: &Refused,
    ) -> Result<Outputs<InternalClosePolicyRefusalSends>, Bug> {
        // The session to close was purged already: nothing to close.
        if let InternalClosePolicyRefusal::NoSession(_) = refusal {
            return Ok(Outputs::new());
        }
        let refusal = match refusal {
            InternalClosePolicyRefusal::NoSession(_) => "NoSession",
            InternalClosePolicyRefusal::NotOwner(_) => "NotOwner",
            InternalClosePolicyRefusal::SessionKept(_) => "SessionKept",
        };
        Err(Bug::new(REFUSAL_UNANSWERED)
            .arg("command", "CloseSession")
            .arg("refusal", refusal))
    }
}

/// The distill session's stream and the close it is owed; none when the event
/// names no session stream.
fn close_for(written: &DistillWritten) -> Option<(Uuid, CloseSession)> {
    let to = Uuid::from_bytes(*parse_id(&written.session).ok()?.as_bytes());
    Some((
        to,
        CloseSession {
            cause: DISTILLED.to_string(),
            requester: None,
            idle: None,
        },
    ))
}

#[cfg(test)]
#[path = "internal_close.test.rs"]
mod tests;
