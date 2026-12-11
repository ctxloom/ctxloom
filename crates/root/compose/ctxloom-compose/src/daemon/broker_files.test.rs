//! The broker's files under a temporary home.

use super::{BrokerRecord, BROKER_FORMAT, BROKER_PID_FILE, BROKER_RECORD_FILE};
use crate::daemon::files::DaemonFiles;
use crate::fixtures;

fn files() -> (file_system::Rooted, DaemonFiles, std::path::PathBuf) {
    let root = fixtures::root();
    let home = root.root().join("home").join(".ctxloom");
    let files = DaemonFiles::new(fixtures::fs(), &home);
    (root, files, home)
}

fn record() -> BrokerRecord {
    BrokerRecord {
        format: BROKER_FORMAT,
        url: "nats://127.0.0.1:4222".to_string(),
        token: "secret".to_string(),
        version: "v2.14.10".to_string(),
    }
}

fn mode_of(path: impl AsRef<std::path::Path>) -> u32 {
    let path = path.as_ref();
    fixtures::fs()
        .metadata(path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .mode
        .expect("unix modes")
        .bits()
        & 0o777
}

/// A published broker record reads back as written, and because it holds the
/// token a client reaches the broker with, its file is 0600 in a 0700 daemon
/// directory: the user's alone.
#[test]
fn a_published_broker_record_reads_back_and_is_private() {
    let (_root, files, home) = files();
    files.publish_broker(&record()).expect("published");
    assert_eq!(files.broker_record(), Some(record()));
    let path = home.join("daemon").join(BROKER_RECORD_FILE);
    assert_eq!(mode_of(&path), 0o600);
    assert_eq!(mode_of(path.parent().expect("a directory")), 0o700);
}

/// A broker record of a format newer than this build reads is no record it
/// can use: it reads as none.
#[test]
fn a_broker_record_of_a_newer_format_reads_as_none() {
    let (_root, files, _) = files();
    files
        .publish_broker(&BrokerRecord {
            format: BROKER_FORMAT + 1,
            ..record()
        })
        .expect("published");
    assert_eq!(files.broker_record(), None);
}

/// A broker record file that is not a record (not JSON) reads as none, not as
/// a failure.
#[test]
fn a_broker_record_that_is_garbage_reads_as_none() {
    let (_root, files, home) = files();
    fixtures::mkdirs(home.join("daemon"));
    fixtures::put_mode(
        home.join("daemon").join(BROKER_RECORD_FILE),
        "{not json",
        0o600,
    );
    assert_eq!(files.broker_record(), None);
}

/// A broker marked down loses its pid and keeps its record: a restart keeps
/// its address, so a client's reconnect finds the same one.
#[test]
fn a_broker_that_is_down_keeps_its_record_and_loses_its_pid() {
    let (_root, files, _) = files();
    files.publish_broker(&record()).expect("published");
    files.record_broker_pid(4242).expect("recorded");
    files.broker_down();
    assert_eq!(files.broker_pid(), None);
    assert_eq!(files.broker_record(), Some(record()));
}

/// Withdrawing the broker removes every file that says there is one (its
/// record, pid, config and give-up), and leaves its log.
#[test]
fn withdrawing_the_broker_removes_its_record_pid_config_and_give_up() {
    let (_root, files, home) = files();
    files.publish_broker(&record()).expect("published");
    files.record_broker_pid(4242).expect("recorded");
    files.write_broker_conf("token").expect("written");
    files
        .record_broker_gave_up("ctxloom-wiring-broker-gave-up", "5 crashes")
        .expect("recorded");
    fixtures::put_mode(home.join("daemon/broker.log"), "line", 0o600);
    files.withdraw_broker();
    assert_eq!(files.broker_record(), None);
    assert_eq!(files.broker_pid(), None);
    assert_eq!(files.broker_gave_up(), None);
    assert!(!fixtures::exists(files.broker_conf_path()));
    assert!(fixtures::exists(files.broker_log_path()), "the log stays");
}

/// The broker's pid reads as none until one is recorded, then as the pid
/// recorded, in a file of mode 0600.
#[test]
fn the_broker_pid_is_the_one_recorded() {
    let (_root, files, home) = files();
    assert_eq!(files.broker_pid(), None);
    files.record_broker_pid(777).expect("recorded");
    assert_eq!(files.broker_pid(), Some(777));
    assert_eq!(mode_of(home.join("daemon").join(BROKER_PID_FILE)), 0o600);
}

/// A recorded broker give-up reads back with its code and why.
#[test]
fn a_broker_give_up_reads_back() {
    let (_root, files, _) = files();
    files
        .record_broker_gave_up("ctxloom-wiring-broker-gave-up", "5 crashes")
        .expect("recorded");
    let gave_up = files.broker_gave_up().expect("a record");
    assert_eq!(gave_up.code, "ctxloom-wiring-broker-gave-up");
    assert_eq!(gave_up.why, "5 crashes");
}

/// The broker store is a cache: wiping it with nothing there is no failure;
/// with files there it empties the store and leaves the ports directory, which
/// clearing the ports then empties.
#[test]
fn wiping_the_broker_store_empties_it_and_is_safe_when_there_is_none() {
    let (_root, files, _) = files();
    files.wipe_broker_store().expect("nothing to wipe");
    files.make_broker_dirs().expect("made");
    fixtures::put_mode(files.broker_store_dir().join("stream.blk"), "x", 0o600);
    fixtures::put_mode(files.broker_ports_dir().join("old.ports"), "x", 0o600);
    files.wipe_broker_store().expect("wiped");
    assert!(!fixtures::exists(
        files.broker_store_dir().join("stream.blk")
    ));
    assert!(
        fixtures::exists(files.broker_ports_dir().join("old.ports")),
        "wiping the store leaves the ports"
    );
    files.clear_broker_ports().expect("cleared");
    assert!(!fixtures::exists(
        files.broker_ports_dir().join("old.ports")
    ));
}
