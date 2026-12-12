//! The internal-close policy: a distill session closes once its answer is
//! written (`DistillWritten`), so no internal session outlives its work.
//!
//! The close is keyed by the kernel from this policy's `NAME` and the event, so
//! a redelivery closes nothing twice, and a session already closed refuses
//! nothing the run depends on. A titler's session is not closed here: it idles
//! between attempts and closes with its target (the close cascade).

use angzarr_embedded::coded_diagnostic::Report;
use angzarr_embedded::markup::{Commands, Policy, PolicyContext};
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::{Any, Payload as _, Registry};
use runs::{DistillWritten, RunAggregate, RunEvent};
use sessions::{parse_id, CloseSession, SessionAggregate};

/// The cause an internal session's close records.
pub const DISTILLED: &str = "distilled";

/// `DistillWritten` on a distill run → `CloseSession` on the distill session.
pub(crate) struct InternalClose;

impl Policy for InternalClose {
    const NAME: &'static str = "ctxloom-policies::internal_close";
    type Source = RunAggregate;
    type Target = SessionAggregate;

    fn on_event(
        &self,
        event: &Any,
        _ctx: &PolicyContext,
    ) -> Result<Option<Commands<SessionAggregate>>, Report> {
        let RunEvent::DistillWritten(written) =
            RunEvent::from_any(event).map_err(|e| Report::of(&e))?
        else {
            return Ok(None);
        };
        Ok(close_for(&written).map(|(to, close)| Commands::none().to(to, close)))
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
        },
    ))
}

/// Registers this module's policies on `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry
        .policy(InternalClose)
        .expect("the internal-close policy registers once");
}

#[cfg(test)]
#[path = "internal_close.test.rs"]
mod tests;
