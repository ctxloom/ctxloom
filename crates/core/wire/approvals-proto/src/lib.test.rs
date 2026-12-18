//! The wire messages carry the names the kernel routes by: a stored event's
//! type URL must never change.

use super::v1;
use prost::Name;

/// The option and status types stay in `ctxloom.approvals.v1`, which the runs depend on.
#[test]
fn the_option_types_are_in_the_approvals_package() {
    let url = v1::ApprovalOption::type_url();
    assert!(url.starts_with("/ctxloom.approvals.v1."), "{url}");
}
