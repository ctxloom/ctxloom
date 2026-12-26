use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use crate::bind::BindPlan;
use crate::tls::CertNames;
use crate::Arrival;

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
