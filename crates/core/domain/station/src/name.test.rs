//! A site's stream is the same stream wherever it is named from.

use super::{station_name, station_root};

/// A site's stream is named `stations/{site}`, and its root is the same for the same site and
/// differs between sites.
#[test]
fn a_sites_stream_root_is_fixed_by_its_id() {
    assert_eq!(station_name("host-1"), "stations/host-1");
    assert_eq!(station_root("host-1"), station_root("host-1"));
    assert_ne!(station_root("host-1"), station_root("host-2"));
}
