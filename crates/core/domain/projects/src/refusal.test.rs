//! A typed refusal maps back to the rejection that raised it, by its type.

use angzarr_embedded::markup::TypedRefusal;

use crate::{ProjectHarpInvalid, ProjectIdentityMismatch, ProjectRejection};

/// Each refusal message of the project commands is the rejection it was
/// raised for, whatever its status.
#[test]
fn test_a_typed_refusal_is_the_rejection_it_was_raised_for() {
    let invalid = TypedRefusal::of(&ProjectHarpInvalid {
        harp: "a/b".to_string(),
        reason: "separator".to_string(),
    });
    assert_eq!(
        ProjectRejection::try_from(&invalid),
        Ok(ProjectRejection::HarpInvalid {
            harp: "a/b".to_string(),
            reason: "separator".to_string()
        })
    );
    let mismatch = TypedRefusal::of(&ProjectIdentityMismatch {
        project: "projects/owl".to_string(),
        root: "/work/owl".to_string(),
        registered_commit: "a".to_string(),
        found_commit: "b".to_string(),
    });
    assert_eq!(
        ProjectRejection::try_from(&mismatch),
        Ok(ProjectRejection::IdentityChanged {
            project: "projects/owl".to_string(),
            root: "/work/owl".to_string(),
            registered_commit: "a".to_string(),
            found_commit: "b".to_string(),
        })
    );
}
