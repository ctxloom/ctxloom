//! The wire messages carry the names the kernel routes by: a stored event's
//! type URL must never change.

use super::v1;
use prost::Name;

/// Every station message's type URL is in the `ctxloom.station.v1` package, since a stored event's type URL must never change.
#[test]
fn every_message_is_in_the_station_package() {
    for url in [
        v1::AttachStation::type_url(),
        v1::RetireStation::type_url(),
        v1::RecordStationCredential::type_url(),
        v1::RecordLapse::type_url(),
        v1::ReportRelease::type_url(),
        v1::StationAttached::type_url(),
        v1::StationTakenOver::type_url(),
        v1::StationLapsed::type_url(),
        v1::StationReleased::type_url(),
        v1::StationCredentialRevoked::type_url(),
        v1::StationCredentialIssued::type_url(),
        v1::StationRetired::type_url(),
        v1::StationHeld::type_url(),
        v1::StaleEpoch::type_url(),
        v1::BootstrapInvalid::type_url(),
        v1::TtlInvalid::type_url(),
        v1::SiteRetired::type_url(),
        v1::DaemonStartMissing::type_url(),
        v1::StationState::type_url(),
    ] {
        assert!(url.starts_with("/ctxloom.station.v1."), "{url}");
    }
}
