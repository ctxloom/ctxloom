//! A test build's count of the work a read does, so a test can say a read
//! scales with the index and not with its square, without timing it.

use std::cell::Cell;

/// What a read did, on this thread.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Work {
    /// Records built from a stream.
    pub records: u64,
    /// Stream roots rendered as their id text.
    pub ids: u64,
    /// Transcript entries cloned.
    pub cloned: u64,
}

thread_local! {
    static WORK: Cell<Work> = const { Cell::new(Work { records: 0, ids: 0, cloned: 0 }) };
}

/// A record was built.
pub fn record() {
    WORK.with(|w| {
        w.set(Work {
            records: w.get().records + 1,
            ..w.get()
        })
    });
}

/// A root was rendered as its id text.
pub fn id() {
    WORK.with(|w| {
        w.set(Work {
            ids: w.get().ids + 1,
            ..w.get()
        })
    });
}

/// `entries` transcript entries were cloned.
pub fn cloned(entries: usize) {
    WORK.with(|w| {
        w.set(Work {
            cloned: w.get().cloned + entries as u64,
            ..w.get()
        })
    });
}

/// The work done since the last call, and the count reset.
pub fn take() -> Work {
    WORK.with(Cell::take)
}
