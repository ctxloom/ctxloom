use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use coded_diagnostic::Diagnostic;

use crate::bind::BindPlan;
use crate::tls::{
    cert_from_env_value, cert_from_environment, cert_to_env_value, CertError, CertNames, PublicCert,
};
use crate::Arrival;

const SEQUENCE_DER: [u8; 5] = [0x30, 0x03, 0x01, 0x02, 0x03];
const SEQUENCE_B64: &str = "MAMBAgM=";

fn loopback4() -> IpAddr {
    IpAddr::V4(Ipv4Addr::LOCALHOST)
}

fn loopback6() -> IpAddr {
    IpAddr::V6(Ipv6Addr::LOCALHOST)
}

fn plan(bind_addr: IpAddr, told: &str, arrival: Arrival) -> BindPlan {
    BindPlan {
        bind_addr,
        told_host: told.to_string(),
        arrival,
        forward_port: false,
    }
}

/// A host run's certificate names the loopback addresses and no DNS names.
#[test]
fn the_host_run_names_the_loopback_addresses_only() {
    let names = CertNames::for_plan(&plan(loopback4(), "127.0.0.1", Arrival::Loopback));
    assert_eq!(names.ips(), vec![loopback4(), loopback6()]);
    assert!(names.dns().is_empty());
}

/// A bridge run's certificate names the gateway address and the host's alias
/// besides loopback.
#[test]
fn a_bridge_run_names_the_gateway_and_the_hosts_alias() {
    let gateway = IpAddr::V4(Ipv4Addr::new(172, 18, 0, 1));
    let names = CertNames::for_plan(&plan(gateway, "host.docker.internal", Arrival::Ip));
    assert_eq!(names.ips(), vec![loopback4(), gateway, loopback6()]);
    assert_eq!(names.dns(), vec!["host.docker.internal".to_string()]);
}

/// A container host alias is a DNS name of the certificate, and a loopback bind
/// is not listed twice.
#[test]
fn an_alias_is_a_name_and_a_loopback_bind_is_not_named_twice() {
    for alias in ["host.containers.internal", "host.lima.internal"] {
        let names = CertNames::for_plan(&plan(loopback4(), alias, Arrival::Loopback));
        assert_eq!(names.dns(), vec![alias.to_string()], "{alias}");
        // The bind is the loopback the list already holds.
        assert_eq!(names.ips(), vec![loopback4(), loopback6()], "{alias}");
    }
}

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

/// Certificate names are sorted and deduplicated.
#[test]
fn names_are_sorted_and_none_is_twice() {
    let names = CertNames::new(
        vec![loopback6(), loopback4(), loopback6()],
        vec!["b".to_string(), "a".to_string(), "b".to_string()],
    );
    assert_eq!(names.ips(), vec![loopback4(), loopback6()]);
    assert_eq!(names.dns(), vec!["a".to_string(), "b".to_string()]);
}
