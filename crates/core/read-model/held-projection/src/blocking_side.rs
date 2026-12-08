//! Which thread may wait on a read model's lock.
//!
//! A lock is held for microseconds, but one that is not let go parks every
//! thread that waits on it. An async worker that waits parks the one thread
//! the listener needs to poll its requests, and once all are parked the
//! daemon answers nothing (a held model lock once did this from the as-of
//! notice). So a lock is taken on the BLOCKING side only: a thread that
//! tokio's blocking pool runs, marked by [`run`] (or [`spawn_blocking`],
//! which does), never inside a task a worker polls.
//!
//! Tokio gives no public way to tell a worker from a blocking-pool thread:
//! both are inside a task, and a worker is itself a blocking-pool thread. So
//! the blocking side marks itself, and a debug or test build panics, naming
//! the lock, when one is taken inside a task without the mark. A thread
//! outside any task (a plain thread, a test's own, a `block_on` caller)
//! waits for no one else and is not refused. A release build checks
//! nothing.

use std::cell::Cell;

thread_local! {
    static MARKED: Cell<u32> = const { Cell::new(0) };
}

/// The mark cleared when dropped, even by a panic.
struct Marked;

impl Marked {
    fn set() -> Marked {
        MARKED.with(|marked| marked.set(marked.get() + 1));
        Marked
    }
}

impl Drop for Marked {
    fn drop(&mut self) {
        MARKED.with(|marked| marked.set(marked.get() - 1));
    }
}

/// `f` run as the blocking side: read-model locks may be taken in it.
pub fn run<T>(f: impl FnOnce() -> T) -> T {
    let _marked = Marked::set();
    f()
}

/// Whether this thread is marked as the blocking side ([`run`]).
pub fn on_blocking_side() -> bool {
    MARKED.with(|marked| marked.get() > 0)
}

/// [`tokio::task::spawn_blocking`] of `f` as the blocking side ([`run`]).
pub fn spawn_blocking<F, T>(f: F) -> tokio::task::JoinHandle<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(move || run(f))
}

/// Panic, naming `lock`, when it is about to be taken inside a task that is
/// not the blocking side. Nothing in a release build.
#[cfg(debug_assertions)]
pub fn refuse_on_worker(lock: &'static str) {
    if !on_blocking_side() && tokio::task::try_id().is_some() {
        panic!(
            "held-projection: `{lock}` locked inside a task off the blocking side: a lock \
             waited on from an async worker parks it, and the daemon answers nothing once \
             every worker is parked; take it in `blocking_side::run` (a `spawn_blocking`)"
        );
    }
}

/// Nothing in a release build: see the debug build's check.
#[cfg(not(debug_assertions))]
pub fn refuse_on_worker(lock: &'static str) {
    let _ = lock;
}

#[cfg(test)]
#[path = "blocking_side.test.rs"]
mod tests;
