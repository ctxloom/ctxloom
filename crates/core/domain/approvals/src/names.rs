//! The ask names' claim aggregate (Q7): one stream per name, holding which
//! ask has it, so an ask's name is unique among its project's asks because
//! a stream is.

use angzarr_embedded::markup::{Context, Failed, PageContext, Report};

use crate::refusal::name_taken;
use crate::{ApprovalNameClaimed, ApprovalNameTaken, ClaimApprovalName, ClaimApprovalNameEmits};

/// A name's claim as its stream holds it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NameClaim {
    pub project_id: String,
    pub ask_id: String,
    /// The root of the ask's stream that holds the name (its text); empty
    /// while free.
    pub approval: String,
}

#[derive(Clone, Debug, Default)]
pub struct ApprovalNameAggregate {
    claim: NameClaim,
}

impl ApprovalNameAggregate {
    /// The folded claim.
    pub fn state(&self) -> &NameClaim {
        &self.claim
    }
}

/// The approvals' generated interface: the proto declares the claim's emits and
/// refusal, and the adapter registered by `register_approval_name` carries the
/// rest. The trait is called by its path: the resource name [`crate::ApprovalName`]
/// holds the plain name.
impl crate::domain::ApprovalName for ApprovalNameAggregate {
    /// Take the name for an ask; nothing when its holder asks again (a
    /// retry), refused when another ask holds it.
    fn claim_approval_name(
        &self,
        cmd: &ClaimApprovalName,
        _ctx: &Context,
    ) -> Result<ClaimApprovalNameEmits<Self>, Failed<ApprovalNameTaken>> {
        if self.claim.approval == cmd.approval {
            return Ok(ClaimApprovalNameEmits::none());
        }
        if !self.claim.approval.is_empty() {
            return Err(name_taken(cmd.ask_id.clone()));
        }
        Ok(ApprovalNameClaimed {
            project_id: cmd.project_id.clone(),
            ask_id: cmd.ask_id.clone(),
            approval: cmd.approval.clone(),
        }
        .into())
    }

    fn apply_approval_name_claimed(
        state: &mut Self,
        event: &ApprovalNameClaimed,
        _page: &PageContext<'_>,
    ) {
        state.claim = NameClaim {
            project_id: event.project_id.clone(),
            ask_id: event.ask_id.clone(),
            approval: event.approval.clone(),
        };
    }

    /// Snapshots the folded claim as its anchor, which holds every field of it.
    fn snapshot(&self) -> Option<crate::state_layer::ApprovalNameState> {
        Some(crate::state_layer::ApprovalNameState {
            project_id: self.claim.project_id.clone(),
            ask_id: self.claim.ask_id.clone(),
            approval: self.claim.approval.clone(),
        })
    }

    fn restore(&mut self, anchor: crate::state_layer::ApprovalNameState) -> Result<(), Report> {
        self.claim = NameClaim {
            project_id: anchor.project_id,
            ask_id: anchor.ask_id,
            approval: anchor.approval,
        };
        Ok(())
    }
}

#[cfg(test)]
#[path = "names.test.rs"]
mod tests;
