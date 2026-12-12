//! A typed refusal maps back to the rejection that raised it, by its type.

use angzarr_embedded::markup::TypedRefusal;

use crate::{ProjectHarpMismatch, ProjectRejection, UnnamedProject};

/// Each refusal message of the project commands is the rejection it was
/// raised for, whatever its status.
#[test]
fn test_a_typed_refusal_is_the_rejection_it_was_raised_for() {
    let unnamed = TypedRefusal::of(&UnnamedProject {
        project_id: "p".to_string(),
    });
    assert_eq!(
        ProjectRejection::try_from(&unnamed),
        Ok(ProjectRejection::NotNamed {
            project_id: "p".to_string()
        })
    );
    let mismatch = TypedRefusal::of(&ProjectHarpMismatch {
        project: "projects/owl".to_string(),
        expected: "hen".to_string(),
    });
    assert_eq!(
        ProjectRejection::try_from(&mismatch),
        Ok(ProjectRejection::HarpMismatch {
            project: "projects/owl".to_string(),
            expected: "hen".to_string()
        })
    );
}
