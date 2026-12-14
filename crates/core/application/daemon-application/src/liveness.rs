//! Which holders are alive: the daemon's in-memory liveness of the leases
//! holders hold. A holder is alive while it holds a stream open to the daemon
//! (a frontend's `WatchRun`, a runner's `Attach`): [`Liveness::holding`]. When
//! the stream ends, the lease's time starts from that end, so a holder that
//! opens one again within it keeps the lease; a holder the daemon has not
//! heard from within its lease's time has lapsed, and only that is recorded
//! (`RecordLeaseLapsed`). A peer that goes silent without closing is turned
//! into an ended stream by HTTP/2 keepalive.
//!
//! This is the daemon runner's own state. The streams' guards and the daemon
//! loop's watch are calls on it; it holds no event, and a restarted daemon
//! rebuilds it by seeing the open leases (each is given its time from the
//! first sight of it) and the streams reopened.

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

/// A stream a holder keeps open to the daemon: while it lives, the holder is
/// alive. Dropping it (the stream ended, however it did) starts the lease's
/// time.
pub struct Holding {
    liveness: Arc<Liveness>,
    key: (String, String),
}

impl Drop for Holding {
    fn drop(&mut self) {
        self.liveness.released(&self.key);
    }
}

/// When each open frontend lease was last heard from, on the daemon's clock.
pub struct Liveness {
    clock: Arc<dyn Monotonic>,
    seen: Mutex<BTreeMap<(String, String), Duration>>,
    /// How many streams each holder of a lease holds open now.
    held: Mutex<BTreeMap<(String, String), usize>>,
}

impl Liveness {
    /// A liveness that knows no lease, on `clock`.
    pub fn new(clock: Arc<dyn Monotonic>) -> Liveness {
        Liveness {
            clock,
            seen: Mutex::new(BTreeMap::new()),
            held: Mutex::new(BTreeMap::new()),
        }
    }

    /// `holder` of the lease on `run` holds a stream open to the daemon, until
    /// the returned guard is dropped.
    pub fn holding(self: &Arc<Liveness>, run: &str, holder: &str) -> Holding {
        let key = (run.to_string(), holder.to_string());
        *self
            .held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(key.clone())
            .or_insert(0) += 1;
        self.renewed(run, holder);
        Holding {
            liveness: Arc::clone(self),
            key,
        }
    }

    /// A stream of `key` ended: when it was the last, the lease's time starts
    /// now.
    fn released(&self, key: &(String, String)) {
        let last = {
            let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
            match held.get_mut(key) {
                Some(count) if *count > 1 => {
                    *count -= 1;
                    false
                }
                Some(_) => {
                    held.remove(key);
                    true
                }
                None => false,
            }
        };
        if last {
            self.renewed(&key.0, &key.1);
        }
    }

    /// Whether `holder` of the lease on `run` holds a stream open now.
    fn is_held(&self, run: &str, holder: &str) -> bool {
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(&(run.to_string(), holder.to_string()))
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
        if self.is_held(run, holder) {
            return false;
        }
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
                // A holder with a stream open is alive: its time starts when
                // the stream ends.
                if self.is_held(&lease.run, &lease.holder) {
                    seen.insert((lease.run.clone(), lease.holder.clone()), now);
                    return false;
                }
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
