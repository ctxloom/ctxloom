//! A rejection as a typed refusal, and back.
//!
//! A name claim refuses with a typed refusal MESSAGE of the protos
//! (`proto/ctxloom/approvals/v1`), under the status its `(refusal_status)`
//! option declares; `TryFrom<&TypedRefusal>` turns it back, keyed by the
//! refusal's TYPE and by nothing else.

use angzarr_embedded::markup::{Failed, TypedRefusal};

use crate::{ApprovalNameTaken, ApprovalsRejection};

/// What `ClaimApprovalName` fails with for a name another ask holds: the typed refusal
/// message, under the status it declares (`Refusal::REFUSAL_STATUS`, read by type).
pub(crate) fn name_taken(ask_id: String) -> Failed<ApprovalNameTaken> {
    Failed::rejected(ApprovalNameTaken { ask_id })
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
