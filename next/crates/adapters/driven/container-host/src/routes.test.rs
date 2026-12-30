//! The routes of the machine, as the kernel lists them.

use super::*;

const TABLE: &str =
    "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
eth0\t00000000\t0100A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0\n\
eth0\t0000A8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0\n\
docker0\t000011AC\t00000000\t0001\t0\t0\t0\t0000FFFF\t0\t0\t0\n";

#[test]
fn each_route_but_the_default_one_is_a_range() {
    assert_eq!(ranges(TABLE), vec!["192.168.0.0/24", "172.17.0.0/16"]);
}

#[test]
fn a_table_with_nothing_in_it_has_no_ranges() {
    assert!(ranges("").is_empty());
    assert!(ranges("Iface\tDestination\n").is_empty());
}
