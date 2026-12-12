//! A site's stream is the same stream wherever it is named from.

use super::{host_site, station_name, station_root, takeover_key};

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

/// The host site of a ctxloom home is one fixed id, the UUIDv5 of `sites/host` in ctxloom's
/// namespace. Each data directory is its own store (K2), so the id needs no directory in it, and
/// it does not change when a home moves. A new value would orphan the host's station stream.
#[test]
fn the_host_site_is_the_pinned_uuid_of_sites_host() {
    assert_eq!(host_site(), "74bc3c6e-0fac-5a6f-a071-cb8b5e2691ae");
    assert_eq!(
        host_site(),
        sessions::root_of("sites/host").to_string(),
        "derived, not typed"
    );
}

/// A takeover's bootstrap is keyed by the site and the request that asked for it, and not by an
/// epoch, so the same request again is the same key even after the first moved the epoch, and
/// another request is a takeover of its own.
#[test]
fn a_takeovers_key_is_its_site_and_request() {
    assert_eq!(
        takeover_key("host-1", "req-1"),
        "station:host-1:takeover:req-1"
    );
    assert_ne!(
        takeover_key("host-1", "req-1"),
        takeover_key("host-1", "req-2")
    );
    assert_ne!(
        takeover_key("host-1", "req-1"),
        takeover_key("host-2", "req-1")
    );
}
