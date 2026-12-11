//! The owner's notice of a child its re-host budget left ended.

use super::budget_notice;

/// The owner's notice names the child that ended and states the re-host limit
/// it exhausted, so the owner knows why it is not coming back.
#[test]
fn the_owners_notice_says_the_child_ended_and_why() {
    let said = budget_notice("kid", 60);
    assert!(said.starts_with("child kid ended"), "{said}");
    assert!(
        said.contains("60 times") && said.contains("limit 60"),
        "{said}"
    );
}
