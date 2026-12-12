//! A rejection and its typed refusal, both ways.

use angzarr_embedded::markup::TypedRefusal;

use super::*;
use crate::RetireStation;

/// Each rejection's typed refusal reads back as that rejection by its message type, fields and
/// all.
#[test]
fn each_refusal_reads_back_as_its_rejection_by_its_type() {
    assert_eq!(
        StationRejection::try_from(&TypedRefusal::of(&StationHeld { epoch: 4 })),
        Ok(StationRejection::StationHeld { epoch: 4 })
    );
    assert_eq!(
        StationRejection::try_from(&TypedRefusal::of(&StaleEpoch {
            seen: 1,
            current: 2
        })),
        Ok(StationRejection::StaleEpoch {
            seen: 1,
            current: 2
        })
    );
    assert_eq!(
        StationRejection::try_from(&TypedRefusal::of(&BootstrapInvalid {})),
        Ok(StationRejection::BootstrapInvalid)
    );
    assert_eq!(
        StationRejection::try_from(&TypedRefusal::of(&TtlInvalid {})),
        Ok(StationRejection::TtlInvalid)
    );
    assert_eq!(
        StationRejection::try_from(&TypedRefusal::of(&DaemonStartMissing {})),
        Ok(StationRejection::DaemonStartMissing)
    );
    assert_eq!(
        StationRejection::try_from(&TypedRefusal::of(&SiteRetired {
            site: "c-1".to_string()
        })),
        Ok(StationRejection::SiteRetired {
            site: "c-1".to_string()
        })
    );
}

/// A message of some other type is not mistaken for a station refusal.
#[test]
fn a_message_that_is_no_refusal_of_ours_is_none_of_ours() {
    let other = TypedRefusal::of(&RetireStation {
        site: "c-1".to_string(),
    });
    assert_eq!(StationRejection::try_from(&other), Err(NotOurs));
}
