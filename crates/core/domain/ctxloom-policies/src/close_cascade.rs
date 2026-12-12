//! The close cascade: a session's close closes each child it held open.
//!
//! Each `CloseSession` is keyed by the kernel from this policy's `NAME` and
//! the `SessionClosed` it answers, so a redelivery closes nothing more. The
//! cascade reaches grandchildren through each child's own `SessionClosed`. A
//! child already closed records nothing (the close is idempotent), so there is
//! no refusal to answer for it. The refusals left (no such session, not the
//! child's owner) mean the owner holds a child that does not exist or is not
//! its own: a bug, so the policy translates none and the kernel dead-letters
//! the command.

use angzarr_embedded::coded_diagnostic::Report;
use angzarr_embedded::markup::{Commands, Policy, PolicyContext};
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::{Any, Payload as _, Registry};
use sessions::{parse_id, CloseSession, SessionAggregate, SessionClosed, SessionEvent, SessionRef};

/// The cause a cascaded close records.
const CASCADE_CAUSE: &str = "cascade";

/// `SessionClosed` on an owner → `CloseSession` on each child it held.
pub(crate) struct CloseCascade;

impl Policy for CloseCascade {
    const NAME: &'static str = "ctxloom-policies::close_cascade";
    type Source = SessionAggregate;
    type Target = SessionAggregate;

    fn on_event(
        &self,
        event: &Any,
        ctx: &PolicyContext,
    ) -> Result<Option<Commands<SessionAggregate>>, Report> {
        let SessionEvent::SessionClosed(closed) =
            SessionEvent::from_any(event).map_err(|e| Report::of(&e))?
        else {
            return Ok(None);
        };
        cascade(&closed, &ctx.source_root().to_string()).map(Some)
    }
}

/// A close of each of `closed`'s children, each asked for by the closed
/// `owner` (its stream root as text), the requester a child's owner check
/// accepts.
fn cascade(closed: &SessionClosed, owner: &str) -> Result<Commands<SessionAggregate>, Report> {
    closed
        .children
        .iter()
        .try_fold(Commands::none(), |commands, child| {
            let root = parse_id(&child.session).map_err(|e| Report::of(&e))?;
            Ok(commands.to(
                Uuid::from_bytes(*root.as_bytes()),
                CloseSession {
                    cause: CASCADE_CAUSE.to_string(),
                    requester: Some(SessionRef {
                        project_id: closed.project_id.clone(),
                        session: owner.to_string(),
                    }),
                },
            ))
        })
}

/// Registers this module's policies on `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry
        .policy(CloseCascade)
        .expect("the close-cascade policy registers once");
}

#[cfg(test)]
#[path = "close_cascade.test.rs"]
mod tests;
