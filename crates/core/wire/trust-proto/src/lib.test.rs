//! The wire messages carry the names the kernel routes by: a stored event's
//! type URL must never change.

use super::{state, v1};
use prost::Name;

/// Every trust message's type URL is in the `ctxloom.trust.v1` package, since a stored event's type URL must never change.
#[test]
fn every_message_is_in_the_trust_package() {
    for url in [
        v1::GrantTrust::type_url(),
        v1::RevokeTrust::type_url(),
        v1::TrustGranted::type_url(),
        v1::TrustRevoked::type_url(),
        v1::PlanStale::type_url(),
    ] {
        assert!(url.starts_with("/ctxloom.trust.v1."), "{url}");
    }
}

/// The trust snapshot state is in a package of its own, versioned apart from its inputs.
#[test]
fn the_state_is_in_a_package_of_its_own() {
    let url = state::v1::TrustState::type_url();
    assert!(url.starts_with("/ctxloom.trust.state.v1."), "{url}");
}
