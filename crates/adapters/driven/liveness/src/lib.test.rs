//! A session's state is the lock's verdict. Go: sessionlock_test.go and
//! session.feature ("The listing takes each session's state from its lock,
//! not its end stamp": held is live, free is ended, no lock file is unknown).

use std::path::Path;
use std::sync::Arc;

use file_system::{Fs, Open, Rooted};
use os::{LockKind, Mode};
use session_ports::{Liveness, LockState, SessionLock};

use super::{LockAt, LockFiles};

/// The ctxloom home, absolute on every host (`C:\home\u\.ctxloom` on
/// Windows): a lock's path is handed to the platform's lock as it is, which
/// takes an absolute one only.
fn home() -> String {
    at("/home/u/.ctxloom")
}

const PROJECT_ID: &str = "p-1";

/// `path`, absolute and spelled the unix way, as this host spells it.
fn at(path: &str) -> String {
    os::host().flavor().from_top(path)
}
const HARP: &str = "amber-swift-owl";

fn locks() -> (Arc<Rooted>, LockFiles) {
    let fs = Arc::new(Rooted::temp().unwrap());
    (fs.clone(), LockFiles::new(fs, home(), PROJECT_ID))
}

/// The lock file of `harp`, made (as a session that ran once made it).
fn made(fs: &Rooted, locks: &LockFiles, harp: &str) -> std::path::PathBuf {
    let path = locks.path(harp);
    fs.create_dir_all(path.parent().unwrap(), Mode::from_bits(0o755))
        .unwrap();
    fs.open(&path, Open::Create(Mode::from_bits(0o600)))
        .unwrap();
    path
}

/// A session's lock lives in the ctxloom home beside the sessions directory, out of reach of a child that writes its own session directory.
#[test]
fn the_lock_sits_beside_the_sessions_directory() {
    let (_, locks) = locks();
    assert_eq!(
        locks.path(HARP),
        Path::new(&at(
            "/home/u/.ctxloom/projects/p-1/locks/amber-swift-owl.lock"
        ))
    );
}

/// A lock file nothing holds proves the session's owner has ended.
#[test]
fn a_lock_nothing_holds_proves_the_owner_ended() {
    let (fs, mut locks) = locks();
    made(&fs, &locks, HARP);
    assert_eq!(locks.lock_state(HARP), LockState::Free);
}

/// A lock a running process holds reads as held, and as free again once the process lets go.
#[test]
fn a_lock_a_running_process_holds_is_live() {
    let (fs, mut locks) = locks();
    let path = made(&fs, &locks, HARP);
    let owner = fs.open(&path, Open::Read).unwrap();
    assert!(fs.os().try_lock(&owner, LockKind::Exclusive).unwrap());
    assert_eq!(locks.lock_state(HARP), LockState::Held);
    drop(owner);
    assert_eq!(
        locks.lock_state(HARP),
        LockState::Free,
        "the owner ended, and the kernel let the lock go"
    );
}

/// With no lock file the state is unproven, and probing never creates one, since a made file would read as free next time.
#[test]
fn no_lock_file_proves_nothing_and_a_probe_makes_none() {
    let (fs, mut locks) = locks();
    assert_eq!(locks.lock_state(HARP), LockState::Unproven);
    assert_eq!(locks.lock_state(HARP), LockState::Unproven);
    assert!(
        !fs.exists(&locks.path(HARP)).unwrap(),
        "a lock file the probe made would read as free on the next"
    );
}

/// Only a regular file is a lock; a directory at its path is unproven.
#[test]
fn a_directory_where_the_lock_should_be_proves_nothing() {
    let (fs, mut locks) = locks();
    fs.create_dir_all(&locks.path(HARP), Mode::from_bits(0o755))
        .unwrap();
    assert_eq!(locks.lock_state(HARP), LockState::Unproven);
}

/// A probe releases the lock before it returns, so a session starting right after can take it.
#[test]
fn a_probe_holds_nothing_after_it_answers() {
    let (fs, mut locks) = locks();
    let path = made(&fs, &locks, HARP);
    assert_eq!(locks.lock_state(HARP), LockState::Free);
    let owner = fs.open(&path, Open::Read).unwrap();
    assert!(
        fs.os().try_lock(&owner, LockKind::Exclusive).unwrap(),
        "the probe let go"
    );
}

/// One session's held lock says nothing of another session's state.
#[test]
fn each_harp_has_its_own_lock() {
    let (fs, mut locks) = locks();
    let a = made(&fs, &locks, "amber-swift-owl");
    made(&fs, &locks, "brisk-copper-moth");
    let owner = fs.open(&a, Open::Read).unwrap();
    assert!(fs.os().try_lock(&owner, LockKind::Exclusive).unwrap());
    assert_eq!(locks.lock_state("amber-swift-owl"), LockState::Held);
    assert_eq!(locks.lock_state("brisk-copper-moth"), LockState::Free);
    assert_eq!(locks.lock_state("calm-dusty-wren"), LockState::Unproven);
}

/// A run holds its session's lock for its life, so a probe reads it live, then ended once it is dropped.
#[test]
fn a_held_session_lock_reads_live_and_let_go_reads_ended() {
    let (fs, mut probe) = locks();
    let mut runner = LockFiles::new(fs.clone(), home(), PROJECT_ID);
    assert_eq!(probe.lock_state(HARP), LockState::Unproven, "no lock yet");
    let held = runner.hold(HARP).expect("the run takes its lock");
    assert_eq!(probe.lock_state(HARP), LockState::Held);
    drop(held);
    assert_eq!(probe.lock_state(HARP), LockState::Free);
}

/// A lock taken at the path a launch names is the file the project's probe reads.
#[test]
fn a_lock_taken_by_the_path_a_launch_names_is_the_one_the_probe_reads() {
    let (fs, mut probe) = locks();
    let named = probe.path(HARP);
    let mut runner = LockAt::new(fs.clone(), named);
    let held = runner.hold(HARP).expect("the run takes the named lock");
    assert_eq!(probe.lock_state(HARP), LockState::Held);
    drop(held);
    assert_eq!(probe.lock_state(HARP), LockState::Free);
}

/// A lock another holder has is refused immediately without waiting, so two runs never own one session.
#[test]
fn a_session_lock_another_holds_is_refused_at_once() {
    let (fs, mut first) = locks();
    let mut second = LockFiles::new(fs.clone(), home(), PROJECT_ID);
    let _held = first.hold(HARP).expect("the first run takes it");
    let started = std::time::Instant::now();
    assert!(second.hold(HARP).is_err(), "a second holder is refused");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(1),
        "refused at once, not after the platform's wait"
    );
    assert_eq!(first.lock_state("brisk-copper-moth"), LockState::Unproven);
}

/// Taking a lock another holds fails as Held, and one whose directory cannot be made fails as Failed.
#[test]
fn a_session_lock_another_holds_is_held_and_one_that_cannot_be_made_failed() {
    let (fs, mut first) = locks();
    let _held = first.hold(HARP).unwrap();
    let mut second = LockFiles::new(fs.clone(), home(), PROJECT_ID);
    assert!(matches!(
        second.hold(HARP),
        Err(session_ports::LockError::Held(_))
    ));
    let (fs, mut blocked) = locks();
    let dir = blocked.path(HARP).parent().unwrap().to_path_buf();
    fs.create_dir_all(dir.parent().unwrap(), Mode::from_bits(0o755))
        .unwrap();
    fs.open(&dir, Open::Create(Mode::from_bits(0o600))).unwrap();
    assert!(matches!(
        blocked.hold(HARP),
        Err(session_ports::LockError::Failed(_))
    ));
}

/// The lock module's doc comments name the ctxloom home, not a directory one level too deep.
#[test]
fn the_lock_doc_comments_name_the_right_directory() {
    let source = include_str!("lib.rs");
    assert!(
        !source.contains("<home>/.ctxloom"),
        "a doc comment is one level too deep"
    );
}

/// `leave` makes a free lock for a run that never started, so the session reads ended rather than unknown.
#[test]
fn a_lock_left_for_a_run_that_never_started_reads_free() {
    let (_, mut locks) = locks();
    assert_eq!(locks.lock_state(HARP), LockState::Unproven);
    locks.leave(HARP).unwrap();
    assert_eq!(locks.lock_state(HARP), LockState::Free);
}

/// `leave` over a lock a live owner holds keeps it held and does not touch the file.
#[test]
fn a_lock_a_live_owner_holds_is_left_held_and_whole() {
    let (fs, mut locks) = locks();
    let path = made(&fs, &locks, HARP);
    let owner = fs.open(&path, Open::Read).unwrap();
    assert!(fs.os().try_lock(&owner, LockKind::Exclusive).unwrap());
    let before = fs.metadata(&path).unwrap().len;
    locks.leave(HARP).unwrap();
    assert_eq!(locks.lock_state(HARP), LockState::Held);
    assert_eq!(fs.metadata(&path).unwrap().len, before);
}

/// A lock file made by `leave` can still be taken by a later owner, who then reads live.
#[test]
fn a_lock_left_is_taken_by_a_later_owner() {
    let (_, mut locks) = locks();
    locks.leave(HARP).unwrap();
    let held = locks.hold(HARP).unwrap();
    assert_eq!(locks.lock_state(HARP), LockState::Held);
    drop(held);
    assert_eq!(locks.lock_state(HARP), LockState::Free);
}
