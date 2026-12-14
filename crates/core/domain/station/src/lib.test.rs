use coded_diagnostic::Diagnostic;

use crate::{diagnostic_samples, StationRejection, EN_US, STATION_DOMAIN};

/// The station aggregate's domain name is the stored string `station`, so existing streams keep
/// resolving.
#[test]
fn the_domain_name_is_station() {
    assert_eq!(STATION_DOMAIN, "station");
}

/// Every station diagnostic has an en-US message and a `station-` prefixed code.
#[test]
fn every_diagnostic_has_a_message_and_its_code_is_prefixed() {
    let (name, catalog) = EN_US;
    assert_eq!(name, "station");
    for sample in diagnostic_samples() {
        let code = sample.code();
        assert!(code.starts_with("station-"), "{code} is prefixed");
        assert!(
            catalog.contains(&format!("{code} =")),
            "{code} has no message"
        );
    }
}

/// A station rejection displays as its code, and the samples hold one of each.
#[test]
fn rejections_display_their_code_and_the_samples_hold_each() {
    assert_eq!(
        StationRejection::BootstrapInvalid.code(),
        "station-bootstrap-invalid"
    );
    assert_eq!(diagnostic_samples().len(), 2);
}
