//! Which frontends are alive: the daemon's in-memory liveness of the leases
//! frontends hold. A holder says it is alive by renewing to the daemon
//! (`RenewLease`), which records nothing in the store; a holder the daemon
//! has not heard from within its lease's time has lapsed, and only that is
//! recorded (`RecordLeaseLapsed`).
//!
//! This is the daemon runner's own state. The API's `RenewLease` is a call on
//! it and the daemon loop's watch is a call on it; it holds no event, and a
//! restarted daemon rebuilds it by seeing the open leases (each is given its
//! time from the first sight of it) and hearing the next renewals.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::Monotonic;

/// A lease a frontend holds that is open: its run's root (text), who holds it
/// and its time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Open {
    pub run: String,
    pub holder: String,
    pub ttl_seconds: u32,
}

/// When each open frontend lease was last heard from, on the daemon's clock.
pub struct Liveness {
    clock: Arc<dyn Monotonic>,
    seen: Mutex<BTreeMap<(String, String), Duration>>,
}

impl Liveness {
    /// A liveness that knows no lease, on `clock`.
    pub fn new(clock: Arc<dyn Monotonic>) -> Liveness {
        Liveness {
            clock,
            seen: Mutex::new(BTreeMap::new()),
        }
    }

    /// `holder` of the lease on `run` (its root as text) renewed it now. A
    /// renewal by one that does not hold the lease keeps nothing alive.
    pub fn renewed(&self, run: &str, holder: &str) {
        let now = self.clock.now();
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((run.to_string(), holder.to_string()), now);
    }

    /// How long ago `holder` of the lease on `run` was last heard from, on the
    /// daemon's clock; none for one this daemon has not heard since it started.
    pub fn heard_ago(&self, run: &str, holder: &str) -> Option<Duration> {
        let now = self.clock.now();
        let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        seen.get(&(run.to_string(), holder.to_string()))
            .map(|last| now.saturating_sub(*last))
    }

    /// Whether `holder` of the lease on `run` was last heard from more than
    /// `ttl_seconds` ago, or never: the evidence that it is silent. A restarted
    /// daemon has heard no one, so every holder is silent to it; whoever decides
    /// on this fences it with the daemon's start.
    pub fn is_silent(&self, run: &str, holder: &str, ttl_seconds: u32) -> bool {
        let now = self.clock.now();
        let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        seen.get(&(run.to_string(), holder.to_string()))
            .is_none_or(|last| {
                now.saturating_sub(*last) > Duration::from_secs(u64::from(ttl_seconds))
            })
    }

    /// Of the leases `open`, the run and holder of each whose holder begins
    /// with `kind` (`frontend:`, `station:`) and was last heard from more than
    /// its time ago. An open lease not seen before is seen now (its time
    /// starts at its first sight); one of this kind no longer open is
    /// forgotten. One liveness serves every kind of holder, so a watch over
    /// one forgets nothing of another's, and a renewal (which names no kind)
    /// reaches whichever watch judges it. The kind must name one: an empty
    /// one would match every holder and bring the interference back.
    pub fn lapsed_within(&self, kind: &str, open: &[Open]) -> Vec<(String, String)> {
        debug_assert!(
            !kind.is_empty(),
            "a watch names the kind of holder it judges"
        );
        let now = self.clock.now();
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        seen.retain(|(run, holder), _| {
            !holder.starts_with(kind)
                || open
                    .iter()
                    .any(|lease| &lease.run == run && &lease.holder == holder)
        });
        open.iter()
            .filter(|lease| {
                let last = *seen
                    .entry((lease.run.clone(), lease.holder.clone()))
                    .or_insert(now);
                now.saturating_sub(last) > Duration::from_secs(u64::from(lease.ttl_seconds))
            })
            .map(|lease| (lease.run.clone(), lease.holder.clone()))
            .collect()
    }
}

#[cfg(test)]
#[path = "liveness.test.rs"]
mod tests;
