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

#[cfg(target_os = "linux")]
#[test]
fn on_linux_a_table_that_cannot_be_read_is_an_error_and_no_range_is_taken_for_none_left_out() {
    // The root has no /proc/net/route: the file that every Linux has is not there to read.
    let addresses = HostAddresses::new(Arc::new(file_system::Rooted::temp().unwrap()));
    let failed = addresses.routes().unwrap_err();
    assert!(
        matches!(failed, container_ports::RuntimeError::Machine { .. }),
        "{failed:?}"
    );
}

#[test]
fn a_table_that_can_be_read_gives_its_ranges() {
    use file_system::Fs as _;
    let fs = Arc::new(file_system::Rooted::temp().unwrap());
    fs.create_dir_all(&os::fixture("/proc/net"), os::Mode::DIR)
        .unwrap();
    fs.write_atomic(
        &os::fixture("/proc/net/route"),
        b"Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n\
eth0\t0000A8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0\n",
        file_system::Perms::Exact(os::Mode::FILE),
    )
    .unwrap();
    assert_eq!(
        HostAddresses::new(fs).routes().unwrap(),
        vec!["192.168.0.0/24"]
    );
}
