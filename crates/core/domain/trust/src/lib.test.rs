use crate::{diagnostic_samples, TrustRejection, EN_US, TRUST_DOMAIN};

/// The trust aggregate's domain name is the stored string `trust`, so existing
/// streams keep resolving.
#[test]
fn the_domain_name_is_trust() {
    assert_eq!(TRUST_DOMAIN, "trust");
}

/// Every trust diagnostic has an en-US message and a `trust-` prefixed code.
#[test]
fn every_diagnostic_has_a_message_and_its_code_is_prefixed() {
    let (name, catalog) = EN_US;
    assert_eq!(name, "trust");
    for sample in diagnostic_samples() {
        let code = sample.code();
        assert!(code.starts_with("trust-"), "{code} is prefixed");
        assert!(
            catalog.contains(&format!("{code} =")),
            "{code} has no message"
        );
    }
}

/// A trust rejection displays as its code, and the diagnostic samples hold the
/// single stale-plan refusal.
#[test]
fn rejections_display_their_code_and_the_samples_are_not_empty() {
    assert_eq!(TrustRejection::PlanStale.to_string(), "trust-plan-stale");
    assert_eq!(diagnostic_samples().len(), 1);
}
