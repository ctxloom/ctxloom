//! The key of a run that has ended: it names the run still, for what its runner has yet to deliver, and opens nothing else; it goes with
//! its record when the runner has gone, or when the daemon is started next.
#![allow(
    clippy::disallowed_methods,
    reason = "test code: the records are in a directory of its own"
)]

use std::sync::Arc;

use runner_wire::wire::Chunk;
use test_dir::TestDir;

use super::*;

const RUN: &str = "call-1.1";
const SESSION: &str = "call-1";

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).expect("a file system"))
}

fn keys(dir: &TestDir) -> Arc<RunDoorKeys> {
    let keys = Arc::new(RunDoorKeys::new(
        fs(),
        dir.path().join("runners"),
        Arc::new(|| Ok([7; 32])),
        1,
    ));
    keys.ensure_session_key(SESSION, RUN).expect("a key");
    keys
}

/// A runner attached as the run.
fn attach(attached: &Attached) -> impl futures::Stream + Send + 'static {
    attached.attach(
        RUN,
        RUN,
        futures::stream::pending::<Result<Chunk, tonic::Status>>(),
    )
}

/// The key of the run, while the daemon holds it.
fn key_of(keys: &RunDoorKeys) -> Token {
    keys.state()
        .runs
        .get(RUN)
        .expect("a key is held")
        .key
        .clone()
}

/// Whether the run has its record on the disk: the door is not open in these tests, so a record is made by hand, as `opened` makes it.
fn put_record(keys: &RunDoorKeys) {
    let held = key_of(keys);
    fs().create_dir_all(&keys.dir, os::Mode::from_bits(0o700))
        .expect("a directory");
    fs().write_atomic(
        &keys.record_path(RUN),
        &DoorRecord {
            worker: String::new(),
            session: SESSION.to_owned(),
            run: RUN.to_owned(),
            endpoint: "https://127.0.0.1:1".to_owned(),
            cert: local_tls::mint(
                &local_tls::CertNames::dialing(std::net::IpAddr::from([127, 0, 0, 1])),
                std::time::SystemTime::now(),
                std::time::Duration::from_secs(60),
            )
            .expect("a certificate")
            .public()
            .clone(),
            key: held,
            pid: 1,
        }
        .encode()
        .expect("a record"),
        Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .expect("written");
}

fn has_record(keys: &RunDoorKeys) -> bool {
    fs().exists(&keys.record_path(RUN)).unwrap_or(false)
}

#[tokio::test]
async fn a_run_that_has_ended_keeps_its_key_for_what_its_runner_delivers_and_opens_nothing_else() {
    let dir = TestDir::new("keys-ended");
    let keys = keys(&dir);
    let attached = Attached::new();
    keys.attached_to(&attached);
    let _runner = attach(&attached);
    put_record(&keys);
    let key = key_of(&keys);
    assert!(keys.keys().has(RUN));
    keys.ended(RUN);
    // It names the run: the projectors' deliveries are let through. It is no key for a fact, a command or a subscription.
    let caller = keys
        .keys()
        .identify(&key.to_text())
        .expect("it names the run");
    assert_eq!(caller.run, RUN);
    assert!(keys.keys().is_ended(RUN));
    assert!(!keys.keys().has(RUN));
    assert!(!keys.holds_run_with_root(&worker_rules::run_root(RUN)));
    assert!(
        has_record(&keys),
        "the record goes with the runner, not before"
    );
}

#[tokio::test]
async fn the_key_and_the_record_of_an_ended_run_go_when_its_runner_has_gone() {
    let dir = TestDir::new("keys-detached");
    let keys = keys(&dir);
    let attached = Attached::new();
    keys.attached_to(&attached);
    let _runner = attach(&attached);
    put_record(&keys);
    let key = key_of(&keys);
    keys.ended(RUN);
    keys.detached(RUN);
    assert!(keys.keys().identify(&key.to_text()).is_none());
    assert!(!has_record(&keys));
}

#[tokio::test]
async fn a_runner_that_goes_while_its_run_lives_takes_nothing_with_it() {
    let dir = TestDir::new("keys-live-detached");
    let keys = keys(&dir);
    let attached = Attached::new();
    keys.attached_to(&attached);
    put_record(&keys);
    let key = key_of(&keys);
    keys.detached(RUN);
    assert!(keys.keys().identify(&key.to_text()).is_some());
}

#[tokio::test]
async fn an_ended_run_whose_runner_is_not_attached_loses_its_key_at_once() {
    let dir = TestDir::new("keys-not-attached");
    let keys = keys(&dir);
    let attached = Attached::new();
    keys.attached_to(&attached);
    put_record(&keys);
    let key = key_of(&keys);
    keys.ended(RUN);
    assert!(keys.keys().identify(&key.to_text()).is_none());
    assert!(!has_record(&keys));
}

/// A daemon that was away and is back: the runner has spoken to it with its key, and attaches again a moment later. The end of the run
/// that it reports in between does not take away the key that its last deliveries need.
#[tokio::test]
async fn an_ended_run_whose_runner_has_spoken_and_is_not_attached_yet_keeps_its_key_until_it_has_gone(
) {
    let dir = TestDir::new("keys-heard");
    let keys = keys(&dir);
    let attached = Attached::new();
    keys.attached_to(&attached);
    put_record(&keys);
    let key = key_of(&keys);
    assert!(keys.keys().identify(&key.to_text()).is_some(), "it speaks");
    keys.ended(RUN);
    assert!(
        keys.keys().identify(&key.to_text()).is_some(),
        "its deliveries are let through"
    );
    assert!(has_record(&keys));
    // It attaches, and goes: then the key goes.
    let _runner = attach(&attached);
    keys.detached(RUN);
    assert!(keys.keys().identify(&key.to_text()).is_none());
    assert!(!has_record(&keys));
}

#[tokio::test]
async fn a_daemon_started_after_one_that_was_killed_keeps_the_key_of_a_run_that_had_ended_until_its_runner_has_gone_or_the_time_to_connect_is_over(
) {
    let dir = TestDir::new("keys-restore");
    let first = keys(&dir);
    let attached = Attached::new();
    first.attached_to(&attached);
    let _runner = attach(&attached);
    put_record(&first);
    let key = key_of(&first);
    first.ended(RUN);
    // The daemon is killed here; the next one reads the directory. The runner may be behind with the last of what it delivers.
    let next = Arc::new(RunDoorKeys::new(
        fs(),
        dir.path().join("runners"),
        Arc::new(|| Ok([8; 32])),
        2,
    ));
    assert_eq!(next.restore(), 1);
    assert!(
        next.keys().identify(&key.to_text()).is_some(),
        "its deliveries are let through"
    );
    assert!(next.keys().is_ended(RUN));
    assert!(
        !next.holds_run_with_root(&worker_rules::run_root(RUN)),
        "and it opens nothing else"
    );
    assert!(has_record(&first));
    // The time to connect is over and nobody is attached: the key and its record go.
    let attached = Attached::new();
    next.attached_to(&attached);
    next.drop_ended_without_a_runner();
    assert!(next.keys().identify(&key.to_text()).is_none());
    assert!(!has_record(&first));
}

#[tokio::test]
async fn when_the_time_to_connect_is_over_the_key_of_an_ended_run_whose_runner_is_attached_stays_until_it_has_gone(
) {
    let dir = TestDir::new("keys-restore-attached");
    let first = keys(&dir);
    let attached = Attached::new();
    first.attached_to(&attached);
    let _earlier = attach(&attached);
    put_record(&first);
    let key = key_of(&first);
    first.ended(RUN);
    let next = Arc::new(RunDoorKeys::new(
        fs(),
        dir.path().join("runners"),
        Arc::new(|| Ok([8; 32])),
        2,
    ));
    assert_eq!(next.restore(), 1);
    let attached = Attached::new();
    next.attached_to(&attached);
    let _runner = attach(&attached);
    next.drop_ended_without_a_runner();
    assert!(next.keys().identify(&key.to_text()).is_some());
    next.detached(RUN);
    assert!(next.keys().identify(&key.to_text()).is_none());
}
