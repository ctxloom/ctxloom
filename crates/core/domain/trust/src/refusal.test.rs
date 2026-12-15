//! A rejection and its typed refusal, both ways.

use angzarr_embedded::markup::{Failed, TypedRefusal};

use super::*;
use crate::{Refusal, RevokeTrust, TrustRejection};

/// A stale-plan typed refusal reads back as the stale-plan rejection by its
/// message type.
#[test]
fn a_stale_plan_reads_back_as_its_rejection_by_its_type() {
    let refusal = TypedRefusal::of(&PlanStale {
        seen: "e-1".to_string(),
        now: "e-2".to_string(),
    });
    assert_eq!(
        TrustRejection::try_from(&refusal),
        Ok(TrustRejection::PlanStale)
    );
}

/// A message of some other type is not mistaken for a trust refusal.
#[test]
fn a_message_that_is_no_refusal_of_ours_is_none_of_ours() {
    let other = TypedRefusal::of(&RevokeTrust {
        name: "n".to_string(),
        project_id: "p".to_string(),
        actor: crate::Actor {
            user: "u".to_string(),
        },
    });
    assert_eq!(TrustRejection::try_from(&other), Err(NotOurs));
}

/// A stale plan is rejected under the status its refusal message declares, not
/// an ad hoc one.
#[test]
fn a_stale_plan_refuses_under_the_status_its_message_declares() {
    let Failed::Rejected(refusal) = plan_stale("e-1".to_string(), "e-2".to_string()) else {
        panic!("not a rejection");
    };
    // The status the proto declares for the message, read back by its type.
    let url = TypedRefusal::of(&*refusal).packed().type_url.clone();
    assert_eq!(
        crate::refusal_status_of(&url),
        Some(<PlanStale as Refusal>::REFUSAL_STATUS)
    );
    assert_eq!(
        TypedRefusal::of(&*refusal),
        TypedRefusal::of(&PlanStale {
            seen: "e-1".to_string(),
            now: "e-2".to_string(),
        })
    );
}
