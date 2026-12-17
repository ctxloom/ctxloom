use prost::Message;
use tidemark::MigrateError;

use super::*;
use local_record::Record;

const BEARER: &str = "4f1c2a7b9e0d3c6a5b8f7e1d2c3b4a5968778695a4b3c2d1e0f1a2b3c4d5e6f7";

fn sample() -> Discovery {
    Discovery {
        stamp: "v0.1.0-abc1234".to_string(),
        pid: 4242,
        endpoint: "https://127.0.0.1:40123".to_string(),
        cert: PublicCert::from_der(vec![0x30, 0x03, 0x01, 0x02, 0x03]).unwrap(),
        bearer: Token::from_text(BEARER).unwrap(),
        home: "/home/u".to_string(),
    }
}

/// The discovery as the file holds it: a local record, JSON.
fn encoded(discovery: &Discovery) -> String {
    String::from_utf8(discovery.to_record().unwrap().encode()).unwrap()
}

fn wire() -> daemon_proto::discovery::v1::Discovery {
    daemon_proto::discovery::v1::Discovery {
        format: 1,
        pid: 4242,
        endpoint: "https://127.0.0.1:40123".to_string(),
        certificate: vec![0x30, 0x03, 0x01, 0x02, 0x03],
        bearer: BEARER.to_string(),
        started_at: None,
        stamp: "v0.1.0-abc1234".to_string(),
        home: "/home/u".to_string(),
    }
}

/// The discovery file is a local-record JSON whose extra fields are the stamp
/// and home, so any client of a local transport can read it, and it round-
/// trips.
#[test]
fn a_discovery_is_a_local_record_and_round_trips() {
    let bytes = sample().to_record().unwrap().encode();
    let record = Record::<DaemonExtra>::decode(&bytes).expect("a record");
    assert_eq!(record.pid, 4242);
    assert_eq!(record.endpoint.url(), "https://127.0.0.1:40123");
    assert_eq!(record.extra.stamp, "v0.1.0-abc1234");
    assert_eq!(record.extra.home, "/home/u");
    assert_eq!(Discovery::decode(&bytes), Some(sample()));
}

/// A record that names no stamp or no home is no discovery, since one daemon
/// runs per OS account and a daemon with no home is no daemon of any.
#[test]
fn a_record_without_a_stamp_or_a_home_is_no_discovery() {
    let record = |stamp: &str, home: &str| {
        let mut json = encoded(&sample());
        json = json
            .replace("v0.1.0-abc1234", stamp)
            .replace("/home/u", home);
        json.into_bytes()
    };
    assert_eq!(Discovery::decode(&record("", "/home/u")), None);
    assert_eq!(Discovery::decode(&record("v1", "")), None);
}

/// The discovery file an older daemon wrote in protobuf's binary encoding is
/// still read, so a daemon already running when the client is upgraded is
/// found.
#[test]
fn an_old_protobuf_file_is_read_as_the_discovery_it_was() {
    assert_eq!(Discovery::decode(&wire().encode_to_vec()), Some(sample()));
    assert_eq!(Discovery::load(&wire().encode_to_vec()), Ok(sample()));
}

/// Garbage, a plaintext or port-0 or empty endpoint, a missing certificate, a
/// bad bearer, or a missing stamp or home all read as no discovery.
#[test]
fn anything_unreadable_is_no_discovery() {
    let with = |change: fn(&mut daemon_proto::discovery::v1::Discovery)| {
        let mut message = wire();
        change(&mut message);
        message.encode_to_vec()
    };
    for bad in [
        Vec::new(),
        vec![0xff, 0xff, 0xff],
        with(|m| m.endpoint = "http://127.0.0.1:40123".to_string()),
        with(|m| m.endpoint = "https://127.0.0.1:0".to_string()),
        with(|m| m.endpoint = String::new()),
        with(|m| m.certificate = Vec::new()),
        with(|m| m.bearer = String::new()),
        with(|m| m.bearer = "not hex".to_string()),
        with(|m| m.bearer = BEARER.to_uppercase()),
        with(|m| m.stamp = String::new()),
        // One daemon per OS account: a file naming no home is unreadable.
        with(|m| m.home = String::new()),
    ] {
        assert_eq!(Discovery::decode(&bad), None, "{bad:?}");
    }
}

/// A discovery file newer than this build reads is a typed too-new error to a
/// loader, while a reader that only asks whether a usable daemon exists still
/// says no.
#[test]
fn a_file_newer_than_this_build_reads_is_a_typed_too_new_error() {
    let mut message = wire();
    message.format = 2;
    assert_eq!(
        Discovery::load(&message.encode_to_vec()),
        Err(DiscoveryError::Version(MigrateError::TooNew {
            found: 2,
            current: 1,
        }))
    );
    // A reader that only asks "is there a usable daemon" still says no.
    assert_eq!(Discovery::decode(&message.encode_to_vec()), None);
}

/// A discovery file with no format stamp is refused as too old.
#[test]
fn an_unstamped_file_is_refused_as_too_old() {
    let mut message = wire();
    message.format = 0;
    assert_eq!(
        Discovery::load(&message.encode_to_vec()),
        Err(DiscoveryError::Version(MigrateError::TooOld {
            found: 0,
            oldest: 1,
        }))
    );
}

/// A discovery's Debug withholds the user's bearer while still showing its
/// stamp and endpoint.
#[test]
fn a_discoverys_debug_withholds_the_bearer() {
    let shown = format!("{:?}", sample());
    assert!(!shown.contains(BEARER), "{shown}");
    assert!(shown.contains("redacted"), "{shown}");
    assert!(shown.contains("v0.1.0-abc1234"), "{shown}");
    assert!(shown.contains("https://127.0.0.1:40123"), "{shown}");
}

/// The daemon's certificate lifetime is 2,592,000 seconds, about a month.
#[test]
fn the_daemons_certificate_lasts_about_a_month() {
    assert_eq!(DAEMON_CERT_LIFETIME_SECONDS, 2_592_000);
}

/// The daemon's directory and file names and the discovery format number are
/// the ones existing installs hold.
#[test]
fn the_files_live_under_the_ctxloom_home() {
    assert_eq!(DAEMON_DIR, "daemon");
    assert_eq!(DAEMON_LOCK_FILE, "daemon.lock");
    assert_eq!(DISCOVERY_FILE, "daemon.discovery");
    assert_eq!(DISCOVERY_FORMAT, 1);
}
