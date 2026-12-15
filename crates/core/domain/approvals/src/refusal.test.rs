use angzarr_embedded::markup::{Failed, TypedRefusal};

use super::*;

/// A name-taken refusal message converts back to its rejection carrying the same field.
#[test]
fn a_name_taken_refusal_reads_back_as_its_rejection() {
    let taken = TypedRefusal::of(&ApprovalNameTaken {
        ask_id: "a".to_string(),
    });
    assert_eq!(
        ApprovalsRejection::try_from(&taken),
        Ok(ApprovalsRejection::NameTaken {
            ask_id: "a".to_string()
        })
    );
}

/// A refusal message belonging to another type is reported as not ours rather than
/// misread.
#[test]
fn a_message_that_is_no_refusal_of_ours_is_none_of_ours() {
    let other = TypedRefusal::of(&crate::ApprovalNameClaimed {
        project_id: "p".to_string(),
        ask_id: "a".to_string(),
        approval: "x".to_string(),
    });
    assert_eq!(ApprovalsRejection::try_from(&other), Err(NotOurs));
}

/// A name already claimed is refused under the status its message type declares.
#[test]
fn a_taken_name_is_refused_under_the_status_its_message_declares() {
    let Failed::Rejected(refusal) = name_taken("a".to_string()) else {
        panic!("not a rejection");
    };
    assert_eq!(refusal.ask_id, "a");
    // The status the proto declares for the message, read back by its type.
    let url = TypedRefusal::of(&*refusal).packed().type_url.clone();
    assert_eq!(
        crate::refusal_status_of(&url),
        Some(<ApprovalNameTaken as crate::Refusal>::REFUSAL_STATUS)
    );
}
