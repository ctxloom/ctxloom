//! Who holds which lock, and for how long, while it is held.
//!
//! A read model's lock (and the daemon's round state) is meant to be held for
//! microseconds. A wedged server shows no lock holder in a stack capture
//! alone: this registry names the holder (the thread) and the lock, so a
//! watcher can say "held for 40 s by this thread" while the hold is still
//! there, which a warning on release never could. It only records; it
//! decides nothing and no component reads it to do work.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// One live hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hold {
    /// Distinct for each hold, so a watcher tells a new one from one it has
    /// already said.
    pub id: u64,
    /// The lock: a model's name, or the daemon's round state.
    pub what: &'static str,
    /// The holding thread's name and id.
    pub thread: String,
    /// How long it has been held, as of the look.
    pub held_for: Duration,
}

struct Entry {
    id: u64,
    what: &'static str,
    thread: String,
    since: Instant,
}

// Diagnostics only: the registry is read by the daemon's health thread to
// say a long hold in the log; nothing decides from it.
static LIVE: Mutex<Vec<Entry>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(1);

/// A lock held, registered until this is dropped. Keep it as long as the
/// lock's guard.
#[must_use = "the hold is registered only while this lives"]
pub struct Holding {
    id: u64,
}

/// Register that the calling thread now holds `what`.
pub fn held(what: &'static str) -> Holding {
    let thread = std::thread::current();
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let entry = Entry {
        id,
        what,
        thread: format!("{} ({:?})", thread.name().unwrap_or("unnamed"), thread.id()),
        since: Instant::now(),
    };
    LIVE.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(entry);
    Holding { id }
}

impl Drop for Holding {
    fn drop(&mut self) {
        let mut live = LIVE.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = live.iter().position(|entry| entry.id == self.id) {
            live.swap_remove(at);
        }
    }
}

/// The holds that have lasted longer than `limit`, oldest first.
pub fn longer_than(limit: Duration) -> Vec<Hold> {
    let now = Instant::now();
    let mut over: Vec<Hold> = LIVE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .filter(|entry| now.saturating_duration_since(entry.since) > limit)
        .map(|entry| Hold {
            id: entry.id,
            what: entry.what,
            thread: entry.thread.clone(),
            held_for: now.saturating_duration_since(entry.since),
        })
        .collect();
    over.sort_by_key(|hold| std::cmp::Reverse(hold.held_for));
    over
}

/// Try `attempt` until it gives a value or `limit` has passed: how a status
/// read takes a lock. A fold holds a lock for microseconds, so a short wait
/// takes it; a holder that does not let go in `limit` is a stuck one, and the
/// read goes on without it rather than queue behind it.
pub fn within<T>(limit: Duration, mut attempt: impl FnMut() -> Option<T>) -> Option<T> {
    let started = Instant::now();
    loop {
        if let Some(taken) = attempt() {
            return Some(taken);
        }
        if started.elapsed() >= limit {
            return None;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// How long a status read waits for one lock.
pub const PATIENCE: Duration = Duration::from_millis(20);

#[cfg(test)]
#[path = "holding.test.rs"]
mod tests;
