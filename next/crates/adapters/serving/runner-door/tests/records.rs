//! The keys of the runs and the files that carry them to their runners: made when a run is wished, written for their owner alone, written
//! again when the daemon has a new address, found again by a daemon that was killed, and gone with the run.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use runner_door::{RunCaller, RunDoorKeys};
use runner_wire::DoorRecord;
use test_dir::TestDir;
use worker_ports::RunDoor as _;

fn fs() -> Arc<dyn file_system::Fs> {
    Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("a file system"))
}

/// An entropy of the test's own: each key is another, and none is guessed.
fn counting() -> runner_door::Entropy {
    let next = Arc::new(AtomicU8::new(1));
    Arc::new(move || Ok([next.fetch_add(1, Ordering::SeqCst); 32]))
}

fn keys_in(dir: &TestDir) -> RunDoorKeys {
    RunDoorKeys::new(fs(), dir.path().join("runners"), counting(), 4242)
}

fn cert() -> local_record::PublicCert {
    local_tls::mint(
        &local_tls::CertNames::dialing(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)),
        std::time::SystemTime::now(),
        runner_door::CERT_LIFETIME,
    )
    .expect("a certificate")
    .public()
    .clone()
}

fn record_of(dir: &TestDir, run: &str) -> Option<DoorRecord> {
    let path: PathBuf = dir.path().join("runners").join(format!("{run}.door"));
    DoorRecord::decode(&fs().read(&path).ok()?)
}

#[test]
fn a_run_that_is_wished_before_the_door_is_open_gets_its_record_when_the_door_opens() {
    let dir = TestDir::new("keys-before");
    let keys = keys_in(&dir);
    keys.ensure_key("amber-quiet-heron", "amber-quiet-heron.1")
        .expect("made");
    assert!(
        record_of(&dir, "amber-quiet-heron.1").is_none(),
        "no address to write yet"
    );
    keys.opened("https://127.0.0.1:4433", cert())
        .expect("written");
    let record = record_of(&dir, "amber-quiet-heron.1").expect("a record");
    assert_eq!(record.endpoint, "https://127.0.0.1:4433");
    assert_eq!(
        keys.keys().identify(&record.key.to_text()),
        Some(RunCaller {
            session: String::new(),
            worker: "amber-quiet-heron".into(),
            run: "amber-quiet-heron.1".into()
        })
    );
}

#[test]
fn a_record_is_for_its_owner_alone() {
    let dir = TestDir::new("keys-private");
    let keys = keys_in(&dir);
    keys.opened("https://127.0.0.1:4433", cert()).expect("open");
    keys.ensure_key("amber-quiet-heron", "amber-quiet-heron.1")
        .expect("made");
    let path = dir.path().join("runners").join("amber-quiet-heron.1.door");
    let meta = fs().metadata(&path).expect("a file");
    assert_eq!(meta.mode, Some(os::Mode::PRIVATE_FILE));
}

#[test]
fn a_key_is_made_once_for_a_run_and_each_run_has_its_own() {
    let dir = TestDir::new("keys-once");
    let keys = keys_in(&dir);
    keys.opened("https://127.0.0.1:4433", cert()).expect("open");
    keys.ensure_key("a-b", "a-b.1").expect("made");
    let first = record_of(&dir, "a-b.1").expect("a record").key;
    keys.ensure_key("a-b", "a-b.1").expect("again");
    assert_eq!(record_of(&dir, "a-b.1").expect("a record").key, first);
    keys.ensure_key("a-b", "a-b.2").expect("another run");
    assert_ne!(record_of(&dir, "a-b.2").expect("a record").key, first);
}

/// A new daemon has a new port and a new certificate: the record that a runner reads is written again, and the key in it is the same.
#[test]
fn a_new_address_is_written_into_the_record_and_the_key_stays() {
    let dir = TestDir::new("keys-moved");
    let keys = keys_in(&dir);
    keys.opened("https://127.0.0.1:4433", cert()).expect("open");
    keys.ensure_key("a-b", "a-b.1").expect("made");
    let before = record_of(&dir, "a-b.1").expect("a record");
    keys.opened("https://127.0.0.1:5544", cert())
        .expect("moved");
    let after = record_of(&dir, "a-b.1").expect("a record");
    assert_eq!(after.endpoint, "https://127.0.0.1:5544");
    assert_ne!(after.cert, before.cert);
    assert_eq!(after.key, before.key);
}

/// The daemon that was killed knows its runs' keys again from their records: the agents went on, and so did their runners.
#[test]
fn a_daemon_that_was_killed_finds_the_keys_of_the_runs_that_live() {
    let dir = TestDir::new("keys-restart");
    let first = keys_in(&dir);
    first
        .opened("https://127.0.0.1:4433", cert())
        .expect("open");
    first.ensure_key("a-b", "a-b.1").expect("made");
    let key = record_of(&dir, "a-b.1").expect("a record").key;
    drop(first);
    let second = keys_in(&dir);
    assert_eq!(second.restore(), 1);
    assert_eq!(
        second.keys().identify(&key.to_text()).map(|c| c.run),
        Some("a-b.1".to_owned())
    );
    // Made again for the same run, it is the same key: a run has one.
    second
        .opened("https://127.0.0.1:6655", cert())
        .expect("open");
    second.ensure_key("a-b", "a-b.1").expect("again");
    assert_eq!(record_of(&dir, "a-b.1").expect("a record").key, key);
}

#[test]
fn a_record_that_cannot_be_read_is_no_key() {
    let dir = TestDir::new("keys-damaged");
    let fs = fs();
    fs.create_dir_all(&dir.path().join("runners"), os::Mode::from_bits(0o700))
        .expect("a dir");
    fs.write_atomic(
        &dir.path().join("runners").join("a-b.1.door"),
        b"{not a record",
        file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .expect("written");
    assert_eq!(keys_in(&dir).restore(), 0);
}

#[test]
fn the_key_of_a_run_ends_with_it_and_its_record_goes() {
    let dir = TestDir::new("keys-revoked");
    let keys = keys_in(&dir);
    keys.opened("https://127.0.0.1:4433", cert()).expect("open");
    keys.ensure_key("a-b", "a-b.1").expect("made");
    keys.ensure_key("a-b", "a-b.2").expect("made");
    let key = record_of(&dir, "a-b.1").expect("a record").key;
    keys.revoke("a-b.1");
    keys.revoke("a-b.1");
    assert!(keys.keys().identify(&key.to_text()).is_none());
    assert!(record_of(&dir, "a-b.1").is_none());
    assert!(
        record_of(&dir, "a-b.2").is_some(),
        "the other run's key is its own"
    );
}

/// The daemon judges, from the workers' own records, which runs live: it is told which hold a key, and revokes those that do not.
#[test]
fn the_runs_that_hold_a_key_are_told_and_a_record_that_no_key_has_is_swept() {
    let dir = TestDir::new("keys-swept");
    let keys = keys_in(&dir);
    keys.opened("https://127.0.0.1:4433", cert()).expect("open");
    keys.ensure_key("a-b", "a-b.1").expect("made");
    keys.ensure_key("c-d", "c-d.1").expect("made");
    let mut runs = keys.runs();
    runs.sort();
    assert_eq!(
        runs,
        [
            ("a-b".to_owned(), "a-b.1".to_owned()),
            ("c-d".to_owned(), "c-d.1".to_owned())
        ]
    );
    keys.revoke("a-b.1");
    // A record that was left by a run whose key is gone.
    let stale = dir.path().join("runners").join("e-f.1.door");
    fs().write_atomic(
        &stale,
        b"x",
        file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .expect("written");
    keys.sweep_records();
    assert!(!fs().exists(&stale).unwrap());
    assert!(record_of(&dir, "c-d.1").is_some());
}

#[test]
fn a_key_that_cannot_be_made_leaves_nothing_behind() {
    let dir = TestDir::new("keys-no-entropy");
    let keys = RunDoorKeys::new(
        fs(),
        dir.path().join("runners"),
        Arc::new(|| Err("no randomness".to_owned())),
        1,
    );
    keys.opened("https://127.0.0.1:4433", cert()).expect("open");
    assert!(keys.ensure_key("a-b", "a-b.1").is_err());
    assert!(record_of(&dir, "a-b.1").is_none());
}

/// A kill between a record's staging and its rename leaves a file with a key in it, which no run's record is: it goes at the next start.
#[test]
fn a_staged_file_that_a_killed_daemon_left_is_removed_at_the_start() {
    let dir = TestDir::new("keys-staged");
    let fs = fs();
    fs.create_dir_all(&dir.path().join("runners"), os::Mode::from_bits(0o700))
        .expect("a dir");
    let staged = dir.path().join("runners").join(".a-b.1.door.x1y2z3.tmp");
    fs.write_atomic(
        &staged,
        b"a key",
        file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .expect("written");
    // A file of another name is not the door's, and stays.
    let other = dir.path().join("runners").join("notes.txt");
    fs.write_atomic(
        &other,
        b"mine",
        file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .expect("written");
    keys_in(&dir).restore();
    assert!(
        !fs.exists(&staged).unwrap(),
        "the staged key is still there"
    );
    assert!(
        fs.exists(&other).unwrap(),
        "a file that is not the door's was removed"
    );
}

/// One record that cannot be written does not keep the others from being written: each is tried, the failures are told, and the one that
/// failed is written when the run's key is asked for again.
#[test]
fn a_record_that_cannot_be_written_does_not_stop_the_records_after_it() {
    let dir = TestDir::new("keys-unwritable");
    let keys = keys_in(&dir);
    keys.ensure_key("a-b", "a-b.1").expect("made");
    keys.ensure_key("c-d", "c-d.1").expect("made");
    keys.ensure_key("e-f", "e-f.1").expect("made");
    // A folder where the first record is to be, so that it cannot be written.
    fs().create_dir_all(
        &dir.path().join("runners").join("a-b.1.door"),
        os::Mode::from_bits(0o700),
    )
    .expect("a folder");
    let failed = keys
        .opened("https://127.0.0.1:4433", cert())
        .expect_err("one failed");
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert!(record_of(&dir, "c-d.1").is_some() && record_of(&dir, "e-f.1").is_some());
    // The obstacle is gone: the key is asked for again (as the start of its run does), and its record is written.
    fs().remove_dir(&dir.path().join("runners").join("a-b.1.door"))
        .expect("removed");
    keys.ensure_key("a-b", "a-b.1").expect("again");
    assert!(record_of(&dir, "a-b.1").is_some());
}

/// A record that says another address than the door's is written again when the key is asked for again.
#[test]
fn a_record_that_names_an_old_address_is_written_again_when_its_key_is_asked_for() {
    let dir = TestDir::new("keys-stale");
    let keys = keys_in(&dir);
    keys.opened("https://127.0.0.1:4433", cert()).expect("open");
    keys.ensure_key("a-b", "a-b.1").expect("made");
    let key = record_of(&dir, "a-b.1").expect("a record").key;
    let new = keys_in(&dir);
    new.restore();
    new.opened("https://127.0.0.1:5544", cert()).expect("open");
    // Put the old record back, as a write that failed leaves it.
    fs().write_atomic(
        &dir.path().join("runners").join("a-b.1.door"),
        &keys_old(&dir),
        file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .expect("a stale record");
    new.ensure_key("a-b", "a-b.1").expect("again");
    let record = record_of(&dir, "a-b.1").expect("a record");
    assert_eq!(record.endpoint, "https://127.0.0.1:5544");
    assert_eq!(
        record.key, key,
        "the run's key is the one in memory, not the one that was in the stale file"
    );
}

fn keys_old(_: &TestDir) -> Vec<u8> {
    DoorRecord {
        session: String::new(),
        worker: "a-b".into(),
        run: "a-b.1".into(),
        endpoint: "https://127.0.0.1:4433".into(),
        cert: cert(),
        key: bearer_token::Token::from_bytes([9; 32]),
        pid: 1,
    }
    .encode()
    .expect("encoded")
}

/// The log that a run's proxy keeps lies beside the run's record (its name, with `.proxy.log` where the record has `.door`) and goes with it.
#[test]
fn the_log_of_a_runs_proxy_lies_beside_its_record_and_goes_with_it() {
    let dir = TestDir::new("keys-proxy-log");
    let keys = keys_in(&dir);
    keys.opened("https://127.0.0.1:4433", cert()).expect("open");
    keys.ensure_key("a-b", "a-b.1").expect("made");
    keys.ensure_key("a-b", "a-b.2").expect("made");
    let record = keys.record_path("a-b.1");
    let log = record.with_extension("proxy.log");
    assert_eq!(log, dir.path().join("runners").join("a-b.1.proxy.log"));
    let other = keys.record_path("a-b.2").with_extension("proxy.log");
    for at in [&log, &other] {
        fs().write_atomic(
            at,
            b"{}\n",
            file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
        )
        .expect("written");
    }
    keys.revoke("a-b.1");
    assert!(!fs().exists(&log).unwrap(), "gone with its record");
    assert!(fs().exists(&other).unwrap(), "the other run's is its own");
    // The log of a run that holds no key is swept with the records.
    keys.revoke("a-b.2");
    fs().write_atomic(
        &other,
        b"x",
        file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .expect("written");
    keys.sweep_records();
    assert!(!fs().exists(&other).unwrap());
}
