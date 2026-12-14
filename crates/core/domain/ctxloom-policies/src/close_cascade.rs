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

use angzarr_embedded::markup::{Outputs, Refused};
use angzarr_embedded::v1::Uuid;
use sessions::{parse_id, CloseSession, SessionClosed, SessionRef, SessionRoot};

use crate::bugs::REFUSAL_UNANSWERED;
use crate::domain::{
    AggregateRoot, Bug, CloseCascadePolicy, CloseCascadePolicyCommand, CloseCascadePolicyRefusal,
    CloseCascadePolicyRefusalSends, CloseCascadePolicySends, PolicyContext,
};

/// The cause a cascaded close records.
const CASCADE_CAUSE: &str = "cascade";

/// `SessionClosed` on an owner → `CloseSession` on each child it held.
#[derive(Clone, Debug, Default)]
pub struct CloseCascade;

impl CloseCascadePolicy for CloseCascade {
    fn session_closed(
        &self,
        closed: &SessionClosed,
        ctx: &PolicyContext,
    ) -> Result<Outputs<CloseCascadePolicySends>, Bug> {
        cascade(closed, &ctx.source_root().to_string())
    }

    fn refused(
        &self,
        command: CloseCascadePolicyCommand,
        refusal: CloseCascadePolicyRefusal,
        _ctx: &Refused,
    ) -> Result<Outputs<CloseCascadePolicyRefusalSends>, Bug> {
        let CloseCascadePolicyCommand::CloseSession(close) = command;
        let refusal = match refusal {
            CloseCascadePolicyRefusal::NoSession(_) => "NoSession",
            CloseCascadePolicyRefusal::NotOwner(_) => "NotOwner",
        };
        Err(Bug::new(REFUSAL_UNANSWERED)
            .arg("command", "CloseSession")
            .arg("refusal", refusal)
            .arg("cause", close.cause))
    }
}

/// A close of each of `closed`'s children, each asked for by the closed
/// `owner` (its stream root as text), the requester a child's owner check
/// accepts.
fn cascade(closed: &SessionClosed, owner: &str) -> Result<Outputs<CloseCascadePolicySends>, Bug> {
    closed
        .children
        .iter()
        .try_fold(Outputs::new(), |outputs, child| {
            let root = parse_id(&child.session)
                .map_err(|_| Bug::new(CHILD_NOT_A_SESSION).arg("session", &child.session))?;
            Ok(outputs.send_to(
                SessionRoot::of(Uuid::from_bytes(*root.as_bytes())),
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

/// A child an owner held that names no session stream: a bug upstream.
const CHILD_NOT_A_SESSION: &str = "policies-child-not-a-session";

#[cfg(test)]
#[path = "close_cascade.test.rs"]
mod tests;
