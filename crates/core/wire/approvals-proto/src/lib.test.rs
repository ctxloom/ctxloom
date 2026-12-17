//! The wire messages carry the names the kernel routes by: a stored event's
//! type URL must never change.

use super::{names, v1};
use prost::Name;

/// Every approval-name message's type URL is in the `ctxloom.approvals.names.v1` package, since a stored event's type URL must never change.
#[test]
fn every_message_is_in_the_approval_names_package() {
    for url in [
        names::v1::ClaimApprovalName::type_url(),
        names::v1::ApprovalNameClaimed::type_url(),
        names::v1::ApprovalNameTaken::type_url(),
    ] {
        assert!(url.starts_with("/ctxloom.approvals.names.v1."), "{url}");
    }
}

/// The option and status types stay in `ctxloom.approvals.v1`, which the runs depend on.
#[test]
fn the_option_types_are_in_the_approvals_package() {
    let url = v1::ApprovalOption::type_url();
    assert!(url.starts_with("/ctxloom.approvals.v1."), "{url}");
}

/// The approval names' snapshot state is in a package of its own, versioned apart from its inputs.
#[test]
fn the_name_state_is_in_a_package_of_its_own() {
    let url = names::state::v1::ApprovalNameState::type_url();
    assert!(
        url.starts_with("/ctxloom.approvals.names.state.v1."),
        "{url}"
    );
}
