//! The addresses of this machine: whatever they are, none is the loopback, and each can be listened on.

use std::net::TcpListener;
use std::sync::Arc;

use container_ports::MachineAddresses;

use super::HostAddresses;

#[test]
fn none_of_the_addresses_is_the_loopback_and_every_one_is_the_machines_own() {
    let found = HostAddresses::new(Arc::new(file_system::Rooted::temp().unwrap()))
        .ipv4()
        .unwrap();
    for address in &found {
        assert!(
            !address.is_loopback() && !address.is_unspecified(),
            "{address}"
        );
        assert!(
            TcpListener::bind((*address, 0)).is_ok(),
            "{address} is not an address of this machine"
        );
    }
    let sorted = {
        let mut sorted = found.clone();
        sorted.sort();
        sorted.dedup();
        sorted
    };
    assert_eq!(found, sorted);
}

#[test]
fn where_the_kernels_table_cannot_be_read_no_range_is_left_out() {
    let addresses = HostAddresses::new(Arc::new(file_system::Rooted::temp().unwrap()));
    assert_eq!(addresses.routes().unwrap(), Vec::<String>::new());
}
