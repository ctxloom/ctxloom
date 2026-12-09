//! Who holds which lock, while it is held.
//!
//! A read model's lock (and the daemon's round state) is meant to be held for
//! microseconds. A wedged server shows no lock holder in a stack capture
//! alone: this registry names the holder (the thread) and the lock. It keeps
//! no time (the core reads no clock): a watcher outside the core notes when it
//! first saw each hold and says the long ones, while they are still held,
//! which a warning on release never could. It only records; it decides
//! nothing and no component reads it to do work.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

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
    /// Where the holder runs: tokio names its async workers and its
    /// blocking-pool threads alike, so the name alone cannot tell them apart.
    pub side: Side,
}

/// Where a hold was taken: what tells a lock parking an async worker from
/// one held long on the blocking side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// On the blocking side ([`crate::blocking_side::run`]).
    Blocking,
    /// Inside a tokio task off the blocking side: an async worker.
    Task,
    /// Outside any task: a plain thread or a `block_on` caller.
    Outside,
}

impl Side {
    /// The side the calling thread is on now.
    fn here() -> Side {
        if crate::blocking_side::on_blocking_side() {
            Side::Blocking
        } else if tokio::task::try_id().is_some() {
            Side::Task
        } else {
            Side::Outside
        }
    }
}

impl std::fmt::Display for Side {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Side::Blocking => "on the blocking side",
            Side::Task => "in a task on an async worker",
            Side::Outside => "outside any task",
        })
    }
}

struct Entry {
    id: u64,
    what: &'static str,
    thread: String,
    side: Side,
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
        side: Side::here(),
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

/// The holds live now, oldest first.
pub fn live() -> Vec<Hold> {
    let mut live: Vec<Hold> = LIVE
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .map(|entry| Hold {
            id: entry.id,
            what: entry.what,
            thread: entry.thread.clone(),
            side: entry.side,
        })
        .collect();
    live.sort_by_key(|hold| hold.id);
    live
}

/// How many times a status read tries a lock, a millisecond apart.
pub const PATIENCE: u32 = 20;

/// Try `attempt` up to [`PATIENCE`] times: how a status read takes a lock. A
/// fold holds a lock for microseconds, so a short wait takes it; a holder
/// that does not let go in that time is a stuck one, and the read goes on
/// without it rather than queue behind it.
pub fn patiently<T>(mut attempt: impl FnMut() -> Option<T>) -> Option<T> {
    for tried in 0..PATIENCE {
        if let Some(taken) = attempt() {
            return Some(taken);
        }
        if tried + 1 < PATIENCE {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    None
}

#[cfg(test)]
#[path = "holding.test.rs"]
mod tests;
