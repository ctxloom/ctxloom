use coded_diagnostic::Diagnostic;

use crate::tls::{
    cert_from_env_value, cert_from_environment, cert_to_env_value, CertError, PublicCert,
};

const SEQUENCE_DER: [u8; 5] = [0x30, 0x03, 0x01, 0x02, 0x03];
const SEQUENCE_B64: &str = "MAMBAgM=";

/// The certificate is passed in the environment as one line of base64 and
/// round-trips, even for a large one.
#[test]
fn the_env_value_is_one_line_of_base64_and_round_trips() {
    let cert = PublicCert::from_der(SEQUENCE_DER.to_vec()).unwrap();
    assert_eq!(cert.der(), SEQUENCE_DER);
    assert_eq!(cert_to_env_value(&cert), SEQUENCE_B64);
    let big = PublicCert::from_der([&[0x30u8][..], &[7u8; 300][..]].concat()).unwrap();
    let value = cert_to_env_value(&big);
    assert!(!value.contains('\n') && !value.contains(' '));
    assert_eq!(cert_from_env_value(&value).unwrap(), big);
}

/// An absent or empty certificate variable is a missing-certificate error, and
/// a valid one reads.
#[test]
fn a_missing_or_empty_value_is_missing() {
    assert_eq!(cert_from_environment(None).unwrap_err(), CertError::Missing);
    assert_eq!(
        cert_from_environment(Some("")).unwrap_err(),
        CertError::Missing
    );
    assert_eq!(
        cert_from_environment(Some(SEQUENCE_B64)).unwrap().der(),
        SEQUENCE_DER
    );
}

/// A garbled certificate value is malformed, reporting only its length and
/// never echoing it.
#[test]
fn a_garbled_value_is_malformed_and_is_not_echoed() {
    for text in [
        "!!!!",
        "MAMBAgM=\n",
        " MAMBAgM=",
        "AAAA",
        "MAMB AgM=",
        "MAM",
    ] {
        let error = cert_from_env_value(text).unwrap_err();
        assert_eq!(
            error,
            CertError::Malformed {
                length: text.len() as u64
            },
            "{text:?}"
        );
        assert_eq!(error.code(), "run-ports-cert-malformed");
    }
}

/// Each certificate error displays as its code and args, and reports the same
/// code.
#[test]
fn the_cert_errors_display_and_report_their_args_exactly() {
    assert_eq!(CertError::Missing.to_string(), "run-ports-cert-missing");
    assert!(CertError::Missing.args().is_empty());
    let malformed = CertError::Malformed { length: 4 };
    assert_eq!(malformed.to_string(), "run-ports-cert-malformed length=4");
    assert_eq!(malformed.args()[0].0, "length");
    assert_eq!(malformed.code(), "run-ports-cert-malformed");
    assert_eq!(CertError::Missing.code(), "run-ports-cert-missing");
}
