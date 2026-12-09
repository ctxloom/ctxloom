//! The registry of what holds the store past a request: the tasks and threads
//! a daemon starts that outlive the call that made them (a watch's pump, a
//! hosted child's recording thread, the write a closed watch owes). Each holds
//! a [`Held`] for as long as it holds the store; shutdown [`Holders::end`]s
//! them and waits for every one to let go, so the store is closed with no
//! holder left and nothing is waited on by guessing.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use tokio::sync::Notify;

struct State {
    ending: AtomicBool,
    told: Notify,
    open: AtomicUsize,
    idle: Notify,
}

/// What a daemon's detached store holders are registered with.
#[derive(Clone)]
pub struct Holders(Arc<State>);

impl Default for Holders {
    fn default() -> Holders {
        Holders(Arc::new(State {
            ending: AtomicBool::new(false),
            told: Notify::new(),
            open: AtomicUsize::new(0),
            idle: Notify::new(),
        }))
    }
}

/// One registered holder: it lets go of its place when dropped, and must be
/// dropped after what it holds (the store's handles) is.
pub struct Held(Holders);

impl Holders {
    /// Register a holder, taken before the task or thread that is it starts.
    pub fn hold(&self) -> Held {
        self.0.open.fetch_add(1, Ordering::SeqCst);
        Held(self.clone())
    }

    /// Resolves once [`Holders::end`] has been called (at once if it has).
    /// A holder races its work against this, and ends when it wins.
    pub async fn ended(&self) {
        loop {
            let told = self.0.told.notified();
            tokio::pin!(told);
            told.as_mut().enable();
            if self.0.ending.load(Ordering::SeqCst) {
                return;
            }
            told.await;
        }
    }

    /// How many holders are registered.
    pub fn open(&self) -> usize {
        self.0.open.load(Ordering::SeqCst)
    }

    /// Tell every holder to end, and return once each has let go.
    pub async fn end(&self) {
        self.0.ending.store(true, Ordering::SeqCst);
        self.0.told.notify_waiters();
        loop {
            let released = self.0.idle.notified();
            tokio::pin!(released);
            released.as_mut().enable();
            if self.open() == 0 {
                return;
            }
            released.await;
        }
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        if self.0 .0.open.fetch_sub(1, Ordering::SeqCst) == 1 {
            self.0 .0.idle.notify_waiters();
        }
    }
}

#[cfg(test)]
#[path = "holders.test.rs"]
mod tests;
