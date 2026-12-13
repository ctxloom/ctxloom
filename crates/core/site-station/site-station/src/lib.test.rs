use crate::{diagnostic_samples, StationError, EN_US};

/// Every station error has an en-US message and a `site-station-` prefixed code.
#[test]
fn every_diagnostic_has_a_message_and_a_prefixed_code() {
    let (name, catalog) = EN_US;
    assert_eq!(name, "site-station");
    for sample in diagnostic_samples() {
        let code = sample.code();
        assert!(code.starts_with("site-station-"), "{code}");
        assert!(
            catalog.contains(&format!("{code} =")),
            "{code} has no message"
        );
    }
    assert_eq!(
        StationError::Unadmitted.to_string(),
        "site-station-unadmitted"
    );
}
