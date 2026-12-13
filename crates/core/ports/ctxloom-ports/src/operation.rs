//! One atomic operation on one of ctxloom's own trees (step 10b U8; S50,
//! D3(a), D4, L12): what a library write does to the files once its intent
//! is recorded. Each leaves the tree as it was or the change made whole:
//!
//! - [`Operation::Replace`]: one file, written under the tree's staging and
//!   renamed over its target;
//! - [`Operation::CreateDir`]: one new directory, built whole under the
//!   staging, then renamed in WITHOUT replacing anything there (NOREPLACE);
//! - [`Operation::Trash`]: one path renamed into the trash slot of its
//!   request, `state/trash/<request id>/<path>`;
//! - [`Operation::Move`]: one path renamed to another, never over one;
//! - [`Operation::Purge`]: the request's own trash slot removed whole (a
//!   sequence's last step, T28, so it leaves no trash; G12(a));
//! - [`Operation::Outside`]: ANOTHER tool's file (step 10c U10, L15), at
//!   its absolute path outside every tree, written whole (atomically,
//!   beside it, as that tool's own files always were) or removed.
//!
//! Every operation that overwrites or takes away files is a COMPARE-AND-SWAP:
//! it names the content ids of the files the plan was evaluated on, and the
//! writer, holding the target's sidecar lock ([`LOCK_DIR`]), reads what is
//! there and refuses ([`Operated::Stale`]) when it is not those, so a change
//! made to a file between the plan's read and the write is never overwritten.
//! The lock is a file of its own, never one on the target (which dies with
//! the rename), so two writes to a path serialise on it; an editor takes no
//! such lock, so a hand edit in the instant between the re-read and the
//! rename is not seen: POSIX offers no way to close that for a writer that
//! does not cooperate.
//!
//! Nothing is ever staged beside its target: staging and trash are below
//! the tree's `state/` (gitignored, outside the library's pathspec). Every
//! path is relative to the tree's directory (its `.ctxloom`), `/`-separated.

use crate::{Failure, Put};

/// The tree's private working state, below its `.ctxloom`.
pub const STATE_DIR: &str = "state";

/// Where a write's locks are kept: one file per target path,
/// `state/locks/<id of the path>`, taken for the compare and the rename.
pub const LOCK_DIR: &str = "state/locks";

/// The tree's write lock, below the tree: one `flock` held for a whole
/// write, from its intent to its last step, so writers on one tree take turns.
pub const WRITE_LOCK: &str = "state/locks/write.lock";

/// Where a write's files are built before they are renamed in: one
/// directory per request, `state/staging/<request id>/`. Swept when a
/// daemon starts (S50).
pub const STAGING_DIR: &str = "state/staging";

/// Where a removal's paths are kept: one slot per request,
/// `state/trash/<request id>/` (L12). Never swept at start.
pub const TRASH_DIR: &str = "state/trash";

/// A file as the plan read it: its path below the tree and the content id
/// of the bytes read there (empty: no file was there).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Base {
    pub path: String,
    pub oid: String,
}

/// One atomic operation on a tree. Each that overwrites or takes away files
/// names the content it was planned on, and the writer refuses
/// ([`Operated::Stale`]) when what is there is not it: a compare-and-swap.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operation {
    /// The file `put.path` written whole over the file whose content id is
    /// `base_oid` (empty: over no file). `new_oid` is the id of what the
    /// intent says it writes: the writer refuses bytes that are not it.
    Replace {
        put: Put,
        base_oid: String,
        new_oid: String,
    },
    /// The new directory `path`, holding `files` (each below it).
    CreateDir { path: String, files: Vec<Put> },
    /// The path taken into the trash slot of the request, its files being
    /// exactly `bases` (the file itself, or every file below a directory).
    /// `None`: a removal decided on the record and no file read (a
    /// session's own directory, which only the daemon writes), made
    /// whatever is there.
    Trash {
        path: String,
        bases: Option<Vec<Base>>,
    },
    /// `from` renamed to `to`: below this tree, or (`into`, step 10b
    /// QUESTIONS 1(a)) below ANOTHER tree, named by its directory.
    Move {
        from: String,
        to: String,
        into: Option<String>,
        /// The files below `from`, as the plan read them.
        bases: Vec<Base>,
    },
    /// The trash slot of the request removed whole; none there is done.
    Purge,
    /// Another tool's file at the ABSOLUTE `path`: `bytes` written whole
    /// (`executable` gives it 0755), or (none) removed with the directories
    /// that leaves empty, up to and never including `keep`. What is there
    /// already is done: a re-run converges.
    Outside {
        path: String,
        bytes: Option<Vec<u8>>,
        executable: bool,
        keep: String,
    },
}

/// A point an operation reaches, where a test-support switch may stop the
/// process (atomic_writes.feature's kill points).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Point {
    /// The files are built under the staging, not yet renamed in.
    Staged,
    /// The path is in the trash slot.
    Trashed,
}

impl Point {
    /// The point's word, as the `test-die-at` switch names it.
    pub fn word(self) -> &'static str {
        match self {
            Point::Staged => "staged",
            Point::Trashed => "trashed",
        }
    }
}

/// What an operation came to, when it did not fail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operated {
    /// The change is in the tree (made now, or already by an earlier try
    /// of the same request).
    Done,
    /// Something is at the path the operation would create (a new
    /// directory's, a move's target): nothing was changed.
    Exists { path: String },
    /// Nothing is at the path the operation would take or move: nothing
    /// was changed.
    Missing { path: String },
    /// What is at `path` is not what the plan was made on: the content id
    /// it expected and the one found (empty: no file; a directory's is the
    /// digest of its files' ids). Nothing was changed.
    Stale {
        path: String,
        expected: String,
        found: String,
    },
}

/// A tree's write lock, held while this lives and released when it drops.
pub struct WriteHold {
    _lock: Option<Box<dyn std::any::Any + Send>>,
}

impl WriteHold {
    /// A guard over `lock`, which is released when the guard drops.
    pub fn over(lock: impl std::any::Any + Send) -> WriteHold {
        WriteHold {
            _lock: Some(Box::new(lock)),
        }
    }

    /// A guard that holds nothing.
    pub fn unheld() -> WriteHold {
        WriteHold { _lock: None }
    }
}

/// The atomic operations on ctxloom's trees, each tree named by its
/// directory (its `.ctxloom`).
pub trait Operations: Send + Sync {
    /// The tree's write lock, taken (waiting a bounded time) and held until
    /// the returned guard drops.
    fn hold(&self, _tree: &str) -> Result<WriteHold, Failure> {
        Ok(WriteHold::unheld())
    }

    /// Carry out `operation` in `tree` for the request `request_id` (its
    /// staging and its trash slot are the request's), telling `at` each
    /// point it reaches. A request's earlier staging is dropped first, so
    /// a retry builds afresh.
    fn operate(
        &self,
        tree: &str,
        request_id: &str,
        operation: &Operation,
        at: &dyn Fn(Point),
    ) -> Result<Operated, Failure>;

    /// Drop what is staged in `tree` for every request but those in `live`
    /// (a daemon's first sight of the tree: what a killed write left there).
    /// A request in `live` is a write still in flight, whose staging is its
    /// own: it is never swept from under it.
    fn sweep_staging(&self, tree: &str, live: &[String]) -> Result<(), Failure>;

    /// Drop the trash slot of `request_id` in `tree`, whole; none there is
    /// done.
    fn purge_slot(&self, tree: &str, request_id: &str) -> Result<(), Failure>;
}

#[cfg(test)]
#[path = "operation.test.rs"]
mod tests;
