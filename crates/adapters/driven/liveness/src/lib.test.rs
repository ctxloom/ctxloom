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

// Landlock design 8A: the lock is beside the sessions directory, in the
// ctxloom home, so a child that writes its own session directory cannot
// reach it (and a held lock never blocks the directory's rename).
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

// session.feature: "a finished session ... with a transcript": the lock file
// is there and free.
#[test]
fn a_lock_nothing_holds_proves_the_owner_ended() {
    let (fs, mut locks) = locks();
    made(&fs, &locks, HARP);
    assert_eq!(locks.lock_state(HARP), LockState::Free);
}

// session.feature: "a session ... that is running again": a held lock is live
// whatever the index says.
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

// session.feature: "a finished session ... with a transcript but no session
// lock": "cannot determine" is never permission.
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

// Go: only a regular file is a lock.
#[test]
fn a_directory_where_the_lock_should_be_proves_nothing() {
    let (fs, mut locks) = locks();
    fs.create_dir_all(&locks.path(HARP), Mode::from_bits(0o755))
        .unwrap();
    assert_eq!(locks.lock_state(HARP), LockState::Unproven);
}

// A probe holds nothing past its answer: a session starting right after it
// can take the lock.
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

// Harps are separate: one session's held lock says nothing of another's.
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

// Defect 1: the run HOLDS its session's lock for its life, so the probe (any
// other process's) reads it live; let go, it reads ended. The lock file is
// made by the hold: a session that never ran has none.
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

// A launch names its session's lock by path (the daemon, which knows the
// project's id, chose it); the run takes THAT file, so the probe of the
// project's locks reads it live.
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

// Defect 1: a lock another holds is refused at once (no wait): two runs never
// own one session at a time.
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

// ------------------------------------------------------ launch locks

use run_ports::NamedLocks;

use super::LaunchLocks;

const LAUNCH: &str = "launch-0a1b2c3d-0000-4000-8000-000000000001";

fn launch_locks() -> (Arc<Rooted>, LaunchLocks) {
    let fs = Arc::new(Rooted::temp().unwrap());
    (fs.clone(), LaunchLocks::new(fs, home()))
}

// A launch's lock is machine-local, under ctxloom's home, named by what it
// guards.
#[test]
fn a_held_launch_lock_names_its_file_under_the_home() {
    let (_, locks) = launch_locks();
    let held = locks.hold_named(LAUNCH).expect("the lock is taken");
    assert_eq!(
        held.path(),
        at("/home/u/.ctxloom/runs/launch-0a1b2c3d-0000-4000-8000-000000000001.lock")
    );
}

// Let go, the lock leaves no file behind (a refused launch leaves nothing).
#[test]
fn a_launch_lock_let_go_leaves_no_file() {
    let (fs, locks) = launch_locks();
    let held = locks.hold_named(LAUNCH).unwrap();
    let path = held.path().to_string();
    drop(held);
    assert!(!fs.exists(Path::new(&path)).unwrap(), "no file is left");
}

// A launch lock another holds is refused at once, as held; one that cannot
// be made is a failure.
#[test]
fn a_launch_lock_another_holds_is_refused_and_one_that_cannot_be_made_failed() {
    let (fs, locks) = launch_locks();
    let _held = locks.hold_named(LAUNCH).unwrap();
    let other = LaunchLocks::new(fs.clone(), home());
    assert!(matches!(
        other.hold_named(LAUNCH),
        Err(run_ports::LockError::Held(_))
    ));
    let (fs, runs) = launch_locks();
    let dir = runs.path(LAUNCH).parent().unwrap().to_path_buf();
    fs.create_dir_all(dir.parent().unwrap(), Mode::from_bits(0o755))
        .unwrap();
    fs.open(&dir, Open::Create(Mode::from_bits(0o600))).unwrap();
    assert!(matches!(
        runs.hold_named(LAUNCH),
        Err(run_ports::LockError::Failed(_))
    ));
}

// A session's lock another process holds is refused as held; its directory
// not made, a failure.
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

// The state directory (`~/.ctxloom` on a default install) is `home`: the
// launch lock is `<home>/runs/<name>.lock`.
#[test]
fn the_scratch_root_and_launch_lock_doc_comments_name_the_right_directory() {
    let source = include_str!("lib.rs");
    assert!(
        !source.contains("<home>/.ctxloom"),
        "a doc comment is one level too deep"
    );
}
