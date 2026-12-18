//! The child-mint policy: an owner's `ChildAdmitted` becomes the child's mint.
//!
//! The admission is the whole evidence the mint needs (the child, its name,
//! its place, its depth, its owner, its axes and its sealed launch), so the policy sends
//! `MintChild` carrying all of it and the child's aggregate decides on that
//! and its own state. The command's id is derived by the kernel from the
//! policy's `NAME` and the event it answers, so a resend of the event repeats
//! nothing; a resend under another id is the aggregate's own no-op (a mint
//! that finds the same child minted records nothing).
//!
//! Only a REAL refusal of the mint (another's session is there, the harp is
//! no name, the child's launch record is missing) fails the launch on the
//! owner, as `RecordChildLaunchFailed` naming the refusal's code, so nothing
//! is dead-lettered and a redelivery can never kill a minted child.

use angzarr_embedded::markup::{Outputs, Refused};
use angzarr_embedded::v1::Uuid;
use sessions::{
    ChildAdmitted, CodedNotice, MintChild, RecordChildLaunchFailed, SessionRef, SessionRejection,
    SessionRoot,
};

use crate::domain::{
    AggregateRoot, Bug, MintOnAdmissionPolicy, MintOnAdmissionPolicyCommand,
    MintOnAdmissionPolicyRefusal, MintOnAdmissionPolicyRefusalSends, MintOnAdmissionPolicySends,
    PolicyContext,
};

/// The root a session id's text names; none for text that is no UUID.
fn root_of_text(text: &str) -> Option<Uuid> {
    uuid::Uuid::parse_str(text).ok().map(Uuid::from)
}

/// `ChildAdmitted` on the owner → the mint of the child, with the admission's
/// evidence.
#[derive(Clone, Debug, Default)]
pub struct MintOnAdmission;

impl MintOnAdmissionPolicy for MintOnAdmission {
    fn child_admitted(
        &self,
        admitted: &ChildAdmitted,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<MintOnAdmissionPolicySends>, Bug> {
        Ok(match mint_of(admitted) {
            Some((child, mint)) => Outputs::new().send_to(SessionRoot::of(child), mint),
            None => Outputs::new(),
        })
    }

    /// A refused mint answered as the owner's `RecordChildLaunchFailed`,
    /// naming the child and the refusal's code.
    fn refused(
        &self,
        command: MintOnAdmissionPolicyCommand,
        refusal: MintOnAdmissionPolicyRefusal,
        ctx: &Refused,
    ) -> Result<Outputs<MintOnAdmissionPolicyRefusalSends>, Bug> {
        let MintOnAdmissionPolicyCommand::MintChild(mint) = command;
        let rejection = match refusal {
            MintOnAdmissionPolicyRefusal::SessionExists(refused) => {
                SessionRejection::SessionExists { harp: refused.harp }
            }
            MintOnAdmissionPolicyRefusal::HarpInvalid(refused) => SessionRejection::HarpInvalid {
                harp: refused.harp,
                reason: refused.reason,
            },
            MintOnAdmissionPolicyRefusal::ChildTargetMissing(refused) => {
                SessionRejection::ChildTargetMissing {
                    field: refused.field,
                }
            }
        };
        Ok(Outputs::new().send_to(
            SessionRoot::of(ctx.source_root()),
            RecordChildLaunchFailed {
                child: Some(SessionRef {
                    project_id: mint.project_id,
                    session: mint.session,
                }),
                notice: Some(CodedNotice::of(&rejection)),
                child_harp: mint.harp,
            },
        ))
    }
}

/// The child's root and the mint its owner's `admitted` owes; none for a
/// child that is no session id.
fn mint_of(admitted: &ChildAdmitted) -> Option<(Uuid, MintChild)> {
    let child = admitted.child.as_ref()?;
    Some((
        root_of_text(&child.session)?,
        MintChild {
            harp: admitted.harp.clone(),
            project_id: child.project_id.clone(),
            project_dir: admitted.child_root.clone(),
            output_dir: admitted.output_dir.clone(),
            depth: admitted.depth,
            owner: admitted.owner.clone(),
            runtime: admitted.runtime.clone(),
            workspace: admitted.workspace.clone(),
            session: child.session.clone(),
            launch: admitted.launch.clone(),
        },
    ))
}

#[cfg(test)]
#[path = "child_mint.test.rs"]
mod tests;
