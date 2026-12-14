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

use angzarr_embedded::markup::{Outputs, Refused};
use angzarr_embedded::v1::Uuid;
use sessions::{
    ChildAdmitted, ClaimName, Claimed, MintChild, NameClaimRoot, RecordChildAdmission,
    RecordChildLaunchFailed, SessionName, SessionRef, SessionRoot,
};

use crate::bugs::REFUSAL_UNANSWERED;
use crate::domain::{
    AdmissionToChildPolicy, AdmissionToChildPolicySends, AggregateRoot, Bug,
    ClaimOnAdmissionPolicy, ClaimOnAdmissionPolicyCommand, ClaimOnAdmissionPolicyRefusal,
    ClaimOnAdmissionPolicyRefusalSends, ClaimOnAdmissionPolicySends, MintOnClaimPolicy,
    MintOnClaimPolicyCommand, MintOnClaimPolicyRefusal, MintOnClaimPolicyRefusalSends,
    MintOnClaimPolicySends, PolicyContext,
};

/// The root a session id's text names; none for text that is no UUID.
fn root_of_text(text: &str) -> Option<Uuid> {
    uuid::Uuid::parse_str(text).ok().map(Uuid::from)
}

/// `ChildAdmitted` on the owner → the admission recorded on the child.
#[derive(Clone, Debug, Default)]
pub struct AdmissionToChild;

impl AdmissionToChildPolicy for AdmissionToChild {
    fn child_admitted(
        &self,
        admitted: &ChildAdmitted,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<AdmissionToChildPolicySends>, Bug> {
        Ok(match admission_of(admitted) {
            Some((child, admission)) => Outputs::new().send_to(SessionRoot::of(child), admission),
            None => Outputs::new(),
        })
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
#[derive(Clone, Debug, Default)]
pub struct ClaimOnAdmission;

impl ClaimOnAdmissionPolicy for ClaimOnAdmission {
    fn child_admitted(
        &self,
        admitted: &ChildAdmitted,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<ClaimOnAdmissionPolicySends>, Bug> {
        Ok(match claim_of(admitted) {
            Some((root, claim)) => Outputs::new().send_to(NameClaimRoot::of(root), claim),
            None => Outputs::new(),
        })
    }

    /// A refused claim answered as the owner's `RecordChildLaunchFailed`,
    /// naming the child and the refusal's type, so the launch fails there and
    /// nothing is dead-lettered.
    fn refused(
        &self,
        command: ClaimOnAdmissionPolicyCommand,
        refusal: ClaimOnAdmissionPolicyRefusal,
        ctx: &Refused,
    ) -> Result<Outputs<ClaimOnAdmissionPolicyRefusalSends>, Bug> {
        let ClaimOnAdmissionPolicyCommand::ClaimName(claim) = command;
        let ClaimOnAdmissionPolicyRefusal::NamesTaken(_) = refusal;
        Ok(Outputs::new().send_to(
            SessionRoot::of(ctx.source_root()),
            RecordChildLaunchFailed {
                child: Some(SessionRef {
                    project_id: claim.project_id,
                    session: claim.session,
                }),
                reason: "NamesTaken".to_string(),
            },
        ))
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
#[derive(Clone, Debug, Default)]
pub struct MintOnClaim;

impl MintOnClaimPolicy for MintOnClaim {
    fn claimed(
        &self,
        claimed: &Claimed,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<MintOnClaimPolicySends>, Bug> {
        Ok(match root_of_text(&claimed.session) {
            Some(holder) => Outputs::new().send_to(SessionRoot::of(holder), MintChild {}),
            None => Outputs::new(),
        })
    }

    fn refused(
        &self,
        _command: MintOnClaimPolicyCommand,
        refusal: MintOnClaimPolicyRefusal,
        _ctx: &Refused,
    ) -> Result<Outputs<MintOnClaimPolicyRefusalSends>, Bug> {
        let refusal = match refusal {
            MintOnClaimPolicyRefusal::SessionExists(_) => "SessionExists",
            MintOnClaimPolicyRefusal::HarpInvalid(_) => "HarpInvalid",
            MintOnClaimPolicyRefusal::ChildTargetMissing(_) => "ChildTargetMissing",
        };
        Err(Bug::new(REFUSAL_UNANSWERED)
            .arg("command", "MintChild")
            .arg("refusal", refusal))
    }
}

#[cfg(test)]
#[path = "child_mint.test.rs"]
mod tests;
