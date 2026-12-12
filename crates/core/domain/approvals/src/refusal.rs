//! A rejection as a typed refusal, and back.
//!
//! A name claim refuses with a typed refusal MESSAGE of the protos
//! (`proto/ctxloom/approvals/v1`), under the status its `(refusal_status)`
//! option declares; `TryFrom<&TypedRefusal>` turns it back, keyed by the
//! refusal's TYPE and by nothing else.

use angzarr_embedded::markup::{Failed, Refuses, TypedRefusal};

use crate::{
    ApprovalNameAggregate, ApprovalNameTaken, ApprovalsRejection, ClaimApprovalName, Refusal,
};

/// What `ClaimApprovalName` fails with for a name another ask holds.
pub(crate) fn name_taken(
    ask_id: String,
) -> Failed<Refuses<ApprovalNameAggregate, ClaimApprovalName>> {
    Failed::Rejected {
        rejection: Refuses::<ApprovalNameAggregate, ClaimApprovalName>::from(ApprovalNameTaken {
            ask_id,
        }),
        status: <ApprovalNameTaken as Refusal>::REFUSAL_STATUS,
    }
}

/// A typed refusal that is none of this domain's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct NotOurs;

/// The rejection a name claim's typed refusal is, by its type.
impl TryFrom<&TypedRefusal> for ApprovalsRejection {
    type Error = NotOurs;

    fn try_from(refusal: &TypedRefusal) -> Result<Self, NotOurs> {
        if let Some(ApprovalNameTaken { ask_id }) = refusal.object() {
            return Ok(ApprovalsRejection::NameTaken { ask_id });
        }
        Err(NotOurs)
    }
}

#[cfg(test)]
#[path = "refusal.test.rs"]
mod tests;
