//! The wire messages carry the names the kernel routes by: a stored event's
//! type URL must never change.

use super::v1;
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
        v1::ClaimProjectName::type_url(),
        v1::ProjectNameClaimed::type_url(),
        v1::ProjectState::type_url(),
        v1::ProjectNameState::type_url(),
    ] {
        assert!(url.starts_with("/ctxloom.projects.v1."), "{url}");
    }
}
