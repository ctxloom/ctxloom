//! The wire messages carry the names the kernel routes by: a stored event's
//! type URL must never change.

use super::v1;
use prost::Name;

/// Every approvals message's type URL is in the `ctxloom.approvals.v1` package, since a stored event's type URL must never change.
#[test]
fn every_message_is_in_the_approvals_package() {
    for url in [
        v1::ClaimApprovalName::type_url(),
        v1::ApprovalNameClaimed::type_url(),
        v1::ApprovalNameTaken::type_url(),
        v1::ApprovalNameState::type_url(),
    ] {
        assert!(url.starts_with("/ctxloom.approvals.v1."), "{url}");
    }
}
