//! A run is held by a lease, and its control and wake are facts (P5, pattern
//! 3 of the messages-only design): the structural half of the spec (what is
//! gone). The behaviour is `runs`' and `sessions`' lease and watch tests,
//! `pending-launches`' `leases.test.rs`, `run-ports`' `lease.test.rs`,
//! `ctxloom-daemon`'s `scheduling.test.rs` and `features/cli/leases.feature`.
//! Each test below fails today. Words are spelled in pieces so this file does
//! not hold them.
//!
//! WHAT STAYS A FILE LOCK, said so a deletion does not overreach:
//! `daemon.lock` (the one daemon per user: a daemon, not a run), and the held
//! facts' append and flush locks (`fact-spool`: mutual exclusion over one
//! file between processes). Neither says whether a run is alive.

use crate::tests::files;

fn source(rel: &str) -> String {
    files::read(super::repo_root().join(rel)).unwrap_or_default()
}

fn exists(rel: &str) -> bool {
    files::exists(super::repo_root().join(rel))
}

fn count(text: &str, word: &str) -> usize {
    text.matches(word).count()
}

/// Rows removed: `FrontendLocks::{ask_to_stop, stop_asked, tell, notice}`,
/// the `<pid>.stop` and `<pid>.notice` files (the frontend polled them every
/// 200 ms). A frontend follows its run's stream: `StopRequested`, and the
/// holder's notice, are commands on it.
#[test]
fn test_no_frontend_is_stopped_or_told_through_a_file() {
    let word_stop = [".st", "op\""].concat();
    let word_notice = [".not", "ice\""].concat();
    let notice_type = ["Frontend", "Notice"].concat();
    for rel in [
        "crates/adapters/driven/liveness/src/frontends.rs",
        "crates/adapters/driven/liveness/src/lib.rs",
        "crates/root/compose/ctxloom-compose/src/frontend.rs",
        "crates/root/lib/ctxloom-wiring/src/daemon/shutdown.rs",
        "crates/root/compose/ctxloom-compose/src/daemon/files.rs",
    ] {
        let text = source(rel);
        for word in [&word_stop, &word_notice, &notice_type] {
            assert_eq!(count(&text, word), 0, "{rel} still names {word}");
        }
    }
}

/// Row removed: the scan of `<home>/.ctxloom/frontends/<pid>.lock` that
/// `ctxloom shutdown` and the drain read live frontends from. The live
/// frontends are the open leases of terminal runs (`pending-launches`'
/// `Leases::open`).
#[test]
fn test_no_frontend_is_found_by_a_lock_file() {
    let name = ["Frontend", "Locks"].concat();
    let mut held = Vec::new();
    for rel in [
        "crates/adapters/driven/liveness/src/lib.rs",
        "crates/root/lib/ctxloom-wiring/src/daemon/shutdown.rs",
        "crates/root/compose/ctxloom-compose/src/daemon/files.rs",
        "crates/root/compose/ctxloom-compose/src/frontend.rs",
        "crates/root/daemon/ctxloom-daemon/src/serve.rs",
        "crates/root/daemon/ctxloom-daemon/src/hosted_terminals.rs",
    ] {
        if count(&source(rel), &name) > 0 {
            held.push(rel);
        }
    }
    assert!(held.is_empty(), "frontends still found by lock: {held:?}");
}

/// Rows removed: the sweep and the adoption's probes of the run's own lock
/// and the session's lock (`RunLocks::{probe, session}`, `LockProbe`,
/// `Sweeper`, `HeldLock`). A run's end for loss is the lease alarm's.
#[test]
fn test_no_judgement_of_a_run_probes_a_lock_file() {
    assert!(
        !exists("crates/core/ports/run-ports/src/locks.rs"),
        "run-ports still has locks.rs"
    );
    let sweeper = ["pub struct ", "Sweeper"].concat();
    let launcher = source("crates/core/application/run-launcher/src/launcher.rs");
    assert_eq!(count(&launcher, &sweeper), 0, "the launcher still sweeps");
    let probe = ["Lock", "Probe"].concat();
    let mut held = Vec::new();
    for rel in [
        "crates/core/application/daemon-application/src/daemon.rs",
        "crates/core/application/daemon-application/src/adopt.rs",
        "crates/core/application/run-launcher/src/launcher.rs",
        "crates/core/application/run-application/src/frontend.rs",
    ] {
        if count(&source(rel), &probe) > 0 {
            held.push(rel);
        }
    }
    assert!(
        held.is_empty(),
        "a run is still judged by a probe: {held:?}"
    );
}

/// Row removed: a run's own lock (`RunLockFiles`, journaled as
/// `RunEnqueued.launcher_lock`). A session's `session.lock` stays, and says
/// whether the session reads live; it judges no run.
#[test]
fn test_no_run_is_held_by_a_lock_file() {
    let files_adapter = source("crates/adapters/driven/liveness/src/lib.rs");
    let word = ["Run", "LockFiles"].concat();
    assert_eq!(count(&files_adapter, &word), 0, "liveness still has {word}");
    // The enqueue no longer journals a lock: its field is reserved.
    let proto = source("proto/ctxloom/runs/v1/runs.proto");
    let named: Vec<&str> = proto
        .lines()
        .filter(|l| l.contains("launcher_lock"))
        .filter(|l| !l.trim_start().starts_with("//") && !l.contains("reserved"))
        .collect();
    assert!(
        named.is_empty(),
        "launcher_lock is still a field: {named:?}"
    );
}

/// Owner ruling 2026-11-27 (RemovalEvidence): the lock a Windows rename was
/// refused for is gone with the lock files. The field is removed, not kept.
#[test]
fn test_no_removal_evidence_names_a_blocking_lock() {
    let proto = source("proto/ctxloom/sessions/v1/projects.proto");
    let word = ["blocking", "_lock"].concat();
    let named: Vec<&str> = proto
        .lines()
        .filter(|l| l.contains(&word))
        .filter(|l| !l.trim_start().starts_with("//") && !l.contains("reserved"))
        .collect();
    assert!(named.is_empty(), "blocking lock still a field: {named:?}");
}

/// Owner ruling 2026-11-27: a renewal is delivered or dropped, never held in
/// the fact-spool, where flushed late it would extend a lease on stale
/// evidence. The hold's decision names the renewal.
#[test]
fn test_a_lease_renewal_is_never_held() {
    let hold = source("crates/core/application/runs-application/src/hold.rs");
    let renewal = ["RecordLease", "Renewed"].concat();
    assert!(
        count(&hold, &renewal) > 0,
        "hold.rs does not exempt a renewal"
    );
}

/// What must NOT go: the one-daemon lock stays a file lock. A guard against
/// deleting too much; green today and after.
#[test]
fn test_the_one_daemon_lock_is_still_a_file_lock() {
    let files = source("crates/root/compose/ctxloom-compose/src/daemon/files.rs");
    assert!(
        count(&files, "pub fn instance_lock_path") == 1,
        "daemon.lock is the one daemon per user: a daemon, not a run"
    );
}

/// The runs' lease policy is one of the daemon's alarm consumers: without it
/// no lease alarm is ever armed or delivered.
#[test]
fn test_the_runs_lease_is_an_alarm_consumer_of_the_daemons_core() {
    let core = source("crates/root/daemon/ctxloom-daemon/src/core_link.rs");
    for word in ["ArmsLeaseExpiry", "DeliverToRuns"] {
        assert!(
            count(&core, word) > 0,
            "core_link.rs does not register {word}"
        );
    }
}

/// Row removed: watches.rs's `changed` (row 5): the daemon's in-memory count
/// of open `WatchSession` calls, from which "wakeable" was read.
#[test]
fn test_no_watch_is_counted_in_memory() {
    let name = ["Session", "Watches"].concat();
    let mut held = Vec::new();
    for rel in [
        "crates/core/application/daemon-application/src/watches.rs",
        "crates/core/application/daemon-application/src/lib.rs",
        "crates/core/application/daemon-api/src/watch.rs",
        "crates/root/daemon/ctxloom-daemon/src/serve.rs",
    ] {
        if count(&source(rel), &name) > 0 {
            held.push(rel);
        }
    }
    assert!(held.is_empty(), "watches still counted in memory: {held:?}");
}

/// Row removed: serve.rs's `tell` (N9): a hosted child's observations
/// buffered in an in-memory channel, lost on a crash. The pump records each
/// as a fact as it hears it.
#[test]
fn test_a_hosted_childs_observations_are_not_buffered_in_a_channel() {
    let serve = source("crates/root/daemon/ctxloom-daemon/src/serve.rs");
    let channel = ["Sender<(String, ", "ChildObservation)>"].concat();
    assert_eq!(count(&serve, &channel), 0, "serve.rs buffers observations");
}

/// A holder renews at the shared cadence, so the frontend and the daemon
/// agree and a test sets the time: the frontend reads `renew_every`, and the
/// test time reaches the daemon a command starts.
#[test]
fn test_the_frontend_renews_at_the_shared_cadence_and_the_test_time_reaches_the_daemon() {
    let frontend = source("crates/root/compose/ctxloom-compose/src/frontend.rs");
    assert!(
        count(&frontend, "renew_every") > 0,
        "the frontend does not renew"
    );
    let spawn = source("crates/root/compose/ctxloom-compose/src/daemon/mod.rs");
    assert!(
        count(&spawn, "CTXLOOM_TEST_LEASE_SECONDS") > 0,
        "the daemon a client spawns is not told the test's lease time"
    );
}

/// The allow file's P5 rows go with the code: each names `P5)`, and the file
/// holds none once P5 lands. Together with P3's and P4's, the file then holds
/// runner state only.
#[test]
fn test_the_handoff_allow_file_holds_no_pattern_three_row() {
    let allow = source("scripts/handoff-allow.txt");
    let marker = ["P", "5)"].concat();
    let rows: Vec<&str> = allow
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter(|l| l.contains(&marker))
        .collect();
    assert!(rows.is_empty(), "P5 rows left: {rows:#?}");
}
