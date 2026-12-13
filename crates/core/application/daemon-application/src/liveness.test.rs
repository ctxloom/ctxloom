//! Which frontends are still alive, held in memory by the daemon's runner:
//! what a renewal says, what a silence for more than a lease's time is, and
//! what a restarted daemon knows (nothing, until it sees the open leases).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use super::{Liveness, Open};
use crate::Monotonic;

#[derive(Default)]
struct Moved(AtomicU64);

impl Moved {
    fn by(&self, seconds: u64) {
        self.0.fetch_add(seconds, Ordering::SeqCst);
    }
}

impl Monotonic for Moved {
    fn now(&self) -> Duration {
        Duration::from_secs(self.0.load(Ordering::SeqCst))
    }
}

fn open(run: &str) -> Open {
    Open {
        run: run.to_string(),
        holder: "frontend:7".to_string(),
        ttl_seconds: 30,
    }
}

fn liveness() -> (Arc<Moved>, Liveness) {
    let clock = Arc::new(Moved::default());
    (Arc::clone(&clock), Liveness::new(clock))
}

/// A lease is still live up to and including its full time since first sight.
#[test]
fn a_lease_seen_within_its_time_has_not_lapsed() {
    let (clock, live) = liveness();
    assert!(live.lapsed_within("frontend:", &[open("a")]).is_empty());
    clock.by(30);
    assert!(
        live.lapsed_within("frontend:", &[open("a")]).is_empty(),
        "exactly its time"
    );
}

/// A holder that has said nothing for longer than its lease time lapses, and
/// the lapse names its run and holder.
#[test]
fn a_silent_holder_lapses_once_its_time_has_passed() {
    let (clock, live) = liveness();
    live.lapsed_within("frontend:", &[open("a")]);
    clock.by(31);
    assert_eq!(
        live.lapsed_within("frontend:", &[open("a")]),
        [("a".to_string(), "frontend:7".to_string())]
    );
}

/// A renewal restarts the lease clock, so the holder lapses only a full time
/// after its last renewal.
#[test]
fn a_renewal_keeps_a_holder_alive_for_its_time_again() {
    let (clock, live) = liveness();
    live.lapsed_within("frontend:", &[open("a")]);
    clock.by(25);
    live.renewed("a", "frontend:7");
    clock.by(25);
    assert!(live.lapsed_within("frontend:", &[open("a")]).is_empty());
    clock.by(6);
    assert_eq!(live.lapsed_within("frontend:", &[open("a")]).len(), 1);
}

/// A restarted daemon knows nothing of past renewals, so each open lease gets
/// its full time from first sight and only the unrenewed one lapses.
#[test]
fn a_restarted_daemon_gives_each_open_lease_its_time_from_first_sight() {
    let (clock, live) = liveness();
    clock.by(1000);
    assert!(live
        .lapsed_within("frontend:", &[open("a"), open("b")])
        .is_empty());
    clock.by(20);
    live.renewed("a", "frontend:7");
    clock.by(15);
    let lapsed = live.lapsed_within("frontend:", &[open("a"), open("b")]);
    assert_eq!(lapsed, [("b".to_string(), "frontend:7".to_string())]);
}

/// A lease that closes is forgotten, so a later lease for the same run does not
/// inherit the old silence.
#[test]
fn a_lease_no_longer_open_is_forgotten_and_a_new_one_starts_fresh() {
    let (clock, live) = liveness();
    live.lapsed_within("frontend:", &[open("a")]);
    clock.by(100);
    assert!(live.lapsed_within("frontend:", &[]).is_empty());
    assert!(
        live.lapsed_within("frontend:", &[open("a")]).is_empty(),
        "seen anew, not stale"
    );
}

/// A renewal from a frontend that is not the lease's holder does not extend the
/// holder's life.
#[test]
fn a_renewal_by_one_that_does_not_hold_the_lease_keeps_nothing_alive() {
    let (clock, live) = liveness();
    live.lapsed_within("frontend:", &[open("a")]);
    clock.by(25);
    live.renewed("a", "frontend:99");
    clock.by(25);
    assert_eq!(live.lapsed_within("frontend:", &[open("a")]).len(), 1);
}

/// One liveness serves frontends and stations: a watch over one kind forgets only that kind, so a
/// station's first sight and renewals survive the frontends' rounds, and a renewal reaches the
/// watch that judges it.
#[test]
fn a_watch_of_one_kind_forgets_nothing_of_the_other() {
    let (clock, live) = liveness();
    let station = |site: &str| Open {
        run: site.to_string(),
        holder: format!("station:{site}:1"),
        ttl_seconds: 30,
    };
    assert!(live.lapsed_within("station:", &[station("h")]).is_empty());
    clock.by(20);
    // The frontends' round hands it no station lease.
    assert!(live.lapsed_within("frontend:", &[]).is_empty());
    live.renewed("h", "station:h:1");
    clock.by(20);
    assert!(
        live.lapsed_within("station:", &[station("h")]).is_empty(),
        "its renewal and its first sight survived the frontends' round"
    );
    clock.by(11);
    assert_eq!(
        live.lapsed_within("station:", &[station("h")]),
        [("h".to_string(), "station:h:1".to_string())]
    );
}

/// A watch must name the kind of holder it judges: an empty kind matches every holder, and
/// would forget the other kinds' entries.
#[test]
#[should_panic(expected = "names the kind")]
fn a_watch_that_names_no_kind_is_refused() {
    let (_, live) = liveness();
    live.lapsed_within("", &[]);
}

/// A holder is silent when it was last heard from more than its time ago, or never: the evidence
/// an attach over a holder carries (fenced by the daemon's start where it is decided).
#[test]
fn a_holder_is_silent_past_its_time_or_when_never_heard() {
    let (clock, live) = liveness();
    assert!(live.is_silent("a", "frontend:7", 30), "never heard");
    live.renewed("a", "frontend:7");
    clock.by(30);
    assert!(!live.is_silent("a", "frontend:7", 30), "exactly its time");
    clock.by(1);
    assert!(live.is_silent("a", "frontend:7", 30));
    live.renewed("a", "frontend:7");
    assert!(
        !live.is_silent("a", "frontend:7", 30),
        "a renewal makes it heard"
    );
}

/// How long ago a holder was last heard is what a status read says of a renewal: none for a
/// holder this daemon has not heard since it started, and the time since for one it has.
#[test]
fn test_heard_ago_is_none_until_a_renewal_and_then_the_time_since() {
    let (clock, live) = liveness();
    assert_eq!(live.heard_ago("run-1", "frontend:7"), None);
    live.renewed("run-1", "frontend:7");
    clock.by(12);
    assert_eq!(
        live.heard_ago("run-1", "frontend:7"),
        Some(Duration::from_secs(12))
    );
    assert_eq!(
        live.heard_ago("run-1", "frontend:8"),
        None,
        "another holder's renewal is not this one's"
    );
}
