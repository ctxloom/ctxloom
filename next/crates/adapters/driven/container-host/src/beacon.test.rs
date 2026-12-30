//! The service hears a word from each connection that says one, and from no other.

use std::io::Write;
use std::net::{Ipv4Addr, TcpStream};
use std::time::{Duration, Instant};

use container_ports::{Beacon, Beacons};

use super::HostBeacons;

fn say(port: u16, word: &str) {
    let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    stream.write_all(word.as_bytes()).unwrap();
}

/// The service has heard `word`: asked of the service itself, which sees a word when its connection has ended.
fn hears(beacon: &dyn Beacon, word: &str) -> bool {
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        if beacon.heard().contains(word) {
            return true;
        }
        std::thread::yield_now();
    }
    false
}

#[test]
fn a_word_that_a_connection_brought_is_heard_and_a_connection_without_one_is_not() {
    let beacon = HostBeacons.start().unwrap();
    TcpStream::connect((Ipv4Addr::LOCALHOST, beacon.port())).unwrap();
    say(beacon.port(), "w3\n");
    assert!(hears(&*beacon, "w3"));
    assert_eq!(beacon.heard().len(), 1, "{:?}", beacon.heard());
}

#[test]
fn what_is_no_word_is_not_kept() {
    let beacon = HostBeacons.start().unwrap();
    say(beacon.port(), "GET / HTTP/1.1");
    say(beacon.port(), "w1");
    assert!(hears(&*beacon, "w1"));
    assert_eq!(beacon.heard().len(), 1);
}

#[test]
fn a_service_that_is_dropped_listens_no_more() {
    let beacon = HostBeacons.start().unwrap();
    let port = beacon.port();
    drop(beacon);
    assert!(TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_err());
}

#[test]
fn a_connection_that_says_nothing_or_says_more_than_a_word_is_counted_but_not_heard() {
    let beacon = HostBeacons.start().unwrap();
    assert_eq!(beacon.connected(), 0);
    say(beacon.port(), "GET http://x/ HTTP/1.1");
    say(beacon.port(), "");
    say(beacon.port(), "word7");
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end && beacon.connected() < 3 {
        std::thread::yield_now();
    }
    assert_eq!(beacon.connected(), 3);
    assert_eq!(beacon.heard().len() <= 1, true);
}
