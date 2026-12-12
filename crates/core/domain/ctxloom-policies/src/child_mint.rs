//! The child-mint policies: an owner's `ChildAdmitted` becomes the child's
//! recorded admission and the claim of its name; the claim becomes its mint.
//!
//! A policy sees one event, and the claim carries none of what the mint is
//! made of, so the admission is recorded on the CHILD's stream beside its
//! pre-mint launch, and `MintChild` decides on that. Each command's id is
//! derived by the kernel from the policy's `NAME` and the event it answers, so
//! a resend of the event repeats nothing.
//!
//! - `ChildAdmitted` → `RecordChildAdmission` on the child (every child).
//! - `ChildAdmitted` → `ClaimName` (an ordinary child). A taken name is
//!   answered as `RecordChildLaunchFailed` on the owner, so the launch fails
//!   there and nothing is dead-lettered.
//! - `Claimed` → `MintChild` on its holder. A claim of a stream that is no
//!   child's mints nothing (`MintChild` records nothing without an admission).
//! - an internal child takes no project-wide name claim: the recorded
//!   admission mints it in the same decision (a policy may not answer its own
//!   stream's event, so no policy can send that mint).

use angzarr_embedded::coded_diagnostic::Report;
use angzarr_embedded::markup::{
    no_refusal_handler, pack_message, Commands, Policy, PolicyContext, Refused,
};
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::{Any, Payload as _, Registry};
use sessions::{
    ChildAdmitted, ClaimName, Claimed, MintChild, NameClaimAggregate, NameClaimEvent,
    RecordChildAdmission, RecordChildLaunchFailed, SessionAggregate, SessionEvent, SessionName,
    SessionRef,
};

/// The root a session id's text names; none for text that is no UUID.
fn root_of_text(text: &str) -> Option<Uuid> {
    uuid::Uuid::parse_str(text).ok().map(Uuid::from)
}

/// `ChildAdmitted` on the owner → the admission recorded on the child.
pub(crate) struct AdmissionToChild;

impl Policy for AdmissionToChild {
    const NAME: &'static str = "ctxloom-policies::child_admission";
    type Source = SessionAggregate;
    type Target = SessionAggregate;

    fn on_event(
        &self,
        event: &Any,
        _: &PolicyContext,
    ) -> Result<Option<Commands<SessionAggregate>>, Report> {
        let SessionEvent::ChildAdmitted(admitted) =
            SessionEvent::from_any(event).map_err(|e| Report::of(&e))?
        else {
            return Ok(None);
        };
        Ok(admission_of(&admitted)
            .map(|(child, admission)| Commands::none().fact(child, admission)))
    }
}

/// The child's root and the admission its owner's `admitted` recorded.
fn admission_of(admitted: &ChildAdmitted) -> Option<(Uuid, RecordChildAdmission)> {
    let child = admitted.child.as_ref()?;
    Some((
        root_of_text(&child.session)?,
        RecordChildAdmission {
            project_id: child.project_id.clone(),
            project_dir: admitted.child_root.clone(),
            output_dir: admitted.output_dir.clone(),
            depth: admitted.depth,
            internal: admitted.internal,
        },
    ))
}

/// `ChildAdmitted` on the owner → the claim of the child's name.
pub(crate) struct ClaimOnAdmission;

impl Policy for ClaimOnAdmission {
    const NAME: &'static str = "ctxloom-policies::child_claim";
    type Source = SessionAggregate;
    type Target = NameClaimAggregate;

    fn on_event(
        &self,
        event: &Any,
        _: &PolicyContext,
    ) -> Result<Option<Commands<NameClaimAggregate>>, Report> {
        let SessionEvent::ChildAdmitted(admitted) =
            SessionEvent::from_any(event).map_err(|e| Report::of(&e))?
        else {
            return Ok(None);
        };
        Ok(claim_of(&admitted).map(|(root, claim)| Commands::none().to(root, claim)))
    }

    fn on_refused(&self, refused: &Refused) -> Result<Any, Report> {
        Self::refusal_answer(refused).ok_or_else(|| no_refusal_handler(refused))
    }
}

impl ClaimOnAdmission {
    /// A refused claim answered as the owner's `RecordChildLaunchFailed`,
    /// naming the child and the refusal's type.
    fn refusal_answer(refused: &Refused) -> Option<Any> {
        let claim = refused.command::<ClaimName>()?;
        let reason = refused
            .refusal_object()?
            .type_url
            .rsplit('.')
            .next()?
            .to_string();
        Some(pack_message(&RecordChildLaunchFailed {
            child: Some(SessionRef {
                project_id: claim.project_id,
                session: claim.session,
            }),
            reason,
        }))
    }
}

/// The claim stream's root and the claim an ordinary child's admission owes;
/// none for an internal child (its name is derived under its parent) or a
/// name that is no session name.
fn claim_of(admitted: &ChildAdmitted) -> Option<(Uuid, ClaimName)> {
    if admitted.internal {
        return None;
    }
    let child = admitted.child.as_ref()?;
    let name = SessionName::new(&child.project_id, &admitted.harp).ok()?;
    Some((
        name.root(),
        ClaimName {
            project_id: child.project_id.clone(),
            harp: admitted.harp.clone(),
            session: child.session.clone(),
        },
    ))
}

/// `Claimed` → the mint of its holder.
pub(crate) struct MintOnClaim;

impl Policy for MintOnClaim {
    const NAME: &'static str = "ctxloom-policies::child_mint_on_claim";
    type Source = NameClaimAggregate;
    type Target = SessionAggregate;

    fn on_event(
        &self,
        event: &Any,
        _: &PolicyContext,
    ) -> Result<Option<Commands<SessionAggregate>>, Report> {
        let NameClaimEvent::Claimed(Claimed { session, .. }) =
            NameClaimEvent::from_any(event).map_err(|e| Report::of(&e))?
        else {
            return Ok(None);
        };
        Ok(root_of_text(&session).map(|holder| Commands::none().to(holder, MintChild {})))
    }
}

/// Registers this module's policies on `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry
        .policy(AdmissionToChild)
        .expect("the child-admission policy registers once")
        .policy(ClaimOnAdmission)
        .expect("the child-claim policy registers once")
        .policy(MintOnClaim)
        .expect("the mint-on-claim policy registers once");
}

#[cfg(test)]
#[path = "child_mint.test.rs"]
mod tests;
