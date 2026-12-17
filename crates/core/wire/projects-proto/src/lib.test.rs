//! The wire messages carry the names the kernel routes by: a stored event's
//! type URL must never change.

use super::{names, state, v1};
use prost::Name;

/// Every projects message's type URL is in the `ctxloom.projects.v1`
/// package, since a stored event's type URL must never change.
#[test]
fn test_every_message_is_in_the_projects_package() {
    for url in [
        v1::NameProject::type_url(),
        v1::RegisterProject::type_url(),
        v1::ProjectNamed::type_url(),
        v1::ProjectRegistered::type_url(),
        v1::ProjectIdentityAdopted::type_url(),
        v1::RecordSealKeySeen::type_url(),
        v1::SealKeySeen::type_url(),
        v1::RecordProjectIdMoved::type_url(),
        v1::ProjectIdMoved::type_url(),
    ] {
        assert!(url.starts_with("/ctxloom.projects.v1."), "{url}");
    }
}

/// The project-name claim's messages are in a package of their own, so a bump of one never
/// cycles the other.
#[test]
fn test_the_name_claim_messages_are_in_their_own_package() {
    for url in [
        names::v1::ClaimProjectName::type_url(),
        names::v1::ProjectNameClaimed::type_url(),
        names::v1::ProjectNameTaken::type_url(),
    ] {
        assert!(url.starts_with("/ctxloom.projects.names.v1."), "{url}");
    }
}

/// Each aggregate's snapshot state is in a package of its own, versioned apart from its inputs, so
/// a change of a fold cycles that state alone.
#[test]
fn test_the_states_are_in_packages_of_their_own() {
    let project = state::v1::ProjectState::type_url();
    assert!(
        project.starts_with("/ctxloom.projects.state.v1."),
        "{project}"
    );
    let claim = names::state::v1::ProjectNameState::type_url();
    assert!(
        claim.starts_with("/ctxloom.projects.names.state.v1."),
        "{claim}"
    );
}
