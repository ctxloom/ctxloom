//! A rejection and its typed refusal, both ways.

use angzarr_embedded::markup::TypedRefusal;

use super::*;

/// Each rejection's typed refusal reads back as that rejection by its message type, fields and
/// all.
#[test]
fn each_refusal_reads_back_as_its_rejection_by_its_type() {
    assert_eq!(
        StationRejection::try_from(&TypedRefusal::of(&BootstrapInvalid {})),
        Ok(StationRejection::BootstrapInvalid)
    );
}

/// A message of some other type is not mistaken for a station refusal.
#[test]
fn a_message_that_is_no_refusal_of_ours_is_none_of_ours() {
    let other = TypedRefusal::of(&crate::RecordStationCredential {
        site: "c-1".to_string(),
        kind: crate::StationCredentialKind::Bootstrap,
        digest: Vec::new(),
    });
    assert_eq!(StationRejection::try_from(&other), Err(NotOurs));
}
