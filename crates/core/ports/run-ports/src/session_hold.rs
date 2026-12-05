//! A session's lock as a daemon holds it for a child it hosts: the path it
//! is at and the guard that lets it go when dropped. (A run is held by its
//! lease, recorded as facts; only a session's file lock is left, and it
//! tells no process whether a run is alive.)

use std::fmt;

pub use session_ports::{Held as SessionHeld, LockError, SessionLock};

/// A lock held: let go when dropped.
pub struct HeldLock {
    path: String,
    _guard: Box<dyn Send>,
}

impl HeldLock {
    /// The lock at `path`, held until `guard` is dropped.
    pub fn new(path: String, guard: impl Send + 'static) -> HeldLock {
        HeldLock {
            path,
            _guard: Box::new(guard),
        }
    }

    /// Its file's absolute path.
    pub fn path(&self) -> &str {
        &self.path
    }
}

impl fmt::Debug for HeldLock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HeldLock")
            .field("path", &self.path)
            .finish()
    }
}

#[cfg(test)]
#[path = "session_hold.test.rs"]
mod tests;
