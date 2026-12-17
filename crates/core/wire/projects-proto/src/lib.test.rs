//! The wire messages carry the names the kernel routes by: a stored event's
//! type URL must never change.

use super::{state, v1};
use prost::Name;

/// Every projects message's type URL is in the `ctxloom.projects.v1`
/// package, since a stored event's type URL must never change.
#[test]
fn test_every_message_is_in_the_projects_package() {
    for url in [
        v1::RegisterProject::type_url(),
        v1::ProjectRegistered::type_url(),
        v1::ProjectIdentityAdopted::type_url(),
        v1::ProjectRootChanged::type_url(),
        v1::RecordSealKeySeen::type_url(),
        v1::SealKeySeen::type_url(),
    ] {
        assert!(url.starts_with("/ctxloom.projects.v1."), "{url}");
    }
}

/// The aggregate's snapshot state is in a package of its own, versioned apart from its inputs, so
/// a change of the fold cycles that state alone.
#[test]
fn test_the_state_is_in_a_package_of_its_own() {
    let project = state::v1::ProjectState::type_url();
    assert!(
        project.starts_with("/ctxloom.projects.state.v1."),
        "{project}"
    );
}
