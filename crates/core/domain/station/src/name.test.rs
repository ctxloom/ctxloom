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

/// A bootstrap's key names the site, the epoch it buys and the digest, so a relaunch's bootstrap
/// for the same epoch is a key of its own, and the same digest again is the same key.
#[test]
fn a_bootstraps_key_is_its_site_epoch_and_digest() {
    use super::bootstrap_key;
    assert_eq!(
        bootstrap_key("host-1", 1, &[0xab, 0x01]),
        "station:host-1:1:bootstrap:ab01"
    );
    assert_ne!(
        bootstrap_key("host-1", 1, &[1]),
        bootstrap_key("host-1", 1, &[2])
    );
    assert_eq!(
        bootstrap_key("host-1", 1, &[1]),
        bootstrap_key("host-1", 1, &[1])
    );
}
