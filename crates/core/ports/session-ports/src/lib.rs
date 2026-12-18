//! The ports the sessions application needs from outside, beyond taskloom's
//! `ports` (which project a call is about, the clock, the delay, command ids)
//! and angzarr-ports' stores. Each is a trait a driven adapter implements;
//! nothing here does I/O.
//!
//! - [`ProjectStores`]: a project's ctxloom store, opened where its project
//!   says (`~/.ctxloom/projects/<id>/ctxloom.db`, D26).
//! - [`Liveness`]: whether a session's owner is running, asked of its lock.
//! - [`SessionFiles`]: a session's directory (its session home, the engine's
//!   native history): no transcript file is in it (owner ruling 87a: the
//!   transcript is read from the session's events).
//! - [`SessionLock`]: the session's liveness lock, held by its run.

use std::future::Future;

#[cfg(feature = "purge")]
use angzarr_embedded::Purge;
use angzarr_embedded::{Processed, ReadStore, Store, StoreError};
use coded_diagnostic::Report;
use ports::Project;

/// An instant, as every recorded event carries one.
pub use angzarr_embedded::Timestamp;

/// A project's ctxloom store, opened where its project says.
pub trait ProjectStores {
    /// A project's store: the base ports, one-moment reads, the positions it
    /// holds, listed (what a catch-up reads when it starts), and, under the
    /// `purge` feature, the purge a session's destroy runs (owner ruling 94b).
    #[cfg(feature = "purge")]
    type Store: Store + ReadStore + Processed + Purge + Send + Sync;
    /// The project's store: the base ports, one-moment reads and the
    /// positions it holds; it cannot purge a stream.
    #[cfg(not(feature = "purge"))]
    type Store: Store + ReadStore + Processed + Send + Sync;

    /// The project's store, to write: opened (and created) on first use and
    /// held after.
    fn open(
        &mut self,
        project: &Project,
    ) -> impl Future<Output = Result<&Self::Store, StoreError>> + Send;

    /// The project's store, to read: `None` if it has none yet, and nothing
    /// is created. A store already held for a write serves it too.
    fn open_existing(
        &mut self,
        project: &Project,
    ) -> impl Future<Output = Result<Option<&Self::Store>, StoreError>> + Send;
}

/// The id a project's directories are named by, for the id its streams are
/// keyed by (its uid): the same id until the project's directories are
/// moved to its harp (owner rulings 2026-12-08 and 2026-12-09), the harp
/// after.
///
/// Directory naming is taskloom's; a project's identity is its id (ruling
/// K4). An implementation asks taskloom's registry, which renamed the
/// directory and keeps the old id as an alias of the new; it never decides
/// which project a client means.
pub trait ProjectDirs: Send + Sync {
    /// The id `project_id`'s directories are named by now.
    fn dir_of(&self, project_id: &str) -> String;
}

/// Directories named by the id given, unmoved: where no registry is asked.
#[derive(Clone, Copy, Debug, Default)]
pub struct SameDirs;

impl ProjectDirs for SameDirs {
    fn dir_of(&self, project_id: &str) -> String {
        project_id.to_string()
    }
}

/// A project's entry in the ctxloom home: `<home>/projects/<project id>`.
fn project_entry(home: &std::path::Path, project_id: &str) -> std::path::PathBuf {
    home.join("projects").join(project_id)
}

/// Where a session's directory is: `<home>/projects/<project id>/sessions/<harp>`,
/// in the ctxloom home and keyed by the project-id marker's id, so a moved
/// repository keeps its sessions and nothing a child writes is in the
/// repository. The one place the path is formed.
pub fn session_dir(home: &std::path::Path, project_id: &str, harp: &str) -> std::path::PathBuf {
    project_entry(home, project_id).join("sessions").join(harp)
}

/// Where a session's lock is: `<home>/projects/<project id>/locks/<harp>.lock`,
/// beside the sessions directory and in no session's own, because the child's
/// home is writable and a lock inside it would be a read-only file under a
/// writable grant. The one place its path is formed (every adapter that
/// takes, probes or names it asks here).
pub fn lock_path(home: &std::path::Path, project_id: &str, harp: &str) -> std::path::PathBuf {
    project_entry(home, project_id)
        .join("locks")
        .join(format!("{harp}.lock"))
}

/// What a session's liveness lock says: the lock and nothing else, never the
/// session's end stamp (Go: `sessionlock.Inspect`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LockState {
    /// The lock is held by a running process.
    Held,
    /// The lock file is there and nothing holds it: the owner ended.
    Free,
    /// No lock file, an unreadable one, or a filesystem whose locks cannot be
    /// trusted: the lock proves nothing, and is never read as free.
    Unproven,
}

/// A session's liveness, asked of its lock without holding anything.
///
/// Synchronous, and it touches the filesystem, as the project identity does.
pub trait Liveness {
    fn lock_state(&mut self, harp: &str) -> LockState;
}

/// A session's liveness lock, HELD: what a run takes for its life so its
/// session reads live (defect 1: no production code took it, so every
/// session read unknown). Let go when dropped, however the run ends; the
/// kernel lets go of it however the process ends.
pub struct Held(#[allow(dead_code)] Box<dyn Send>);

impl Held {
    /// A held lock, let go when `guard` is dropped.
    pub fn new(guard: impl Send + 'static) -> Held {
        Held(Box::new(guard))
    }
}

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Held")
    }
}

/// Why a lock was not taken, by kind: another process holds it (the session
/// or run is live, a decline), or its file could not be made or opened (a
/// failure).
#[derive(Debug)]
pub enum LockError {
    /// Another process holds it.
    Held(Report),
    /// The lock file, or its directory, could not be made or opened.
    Failed(Report),
}

impl LockError {
    /// What the lock said, whatever its kind.
    pub fn report(&self) -> &Report {
        match self {
            LockError::Held(report) | LockError::Failed(report) => report,
        }
    }
}

/// Taking a session's liveness lock (the one [`Liveness`] probes), to hold.
///
/// Synchronous, and it touches the filesystem, as the probe does.
pub trait SessionLock: Send {
    /// Take `harp`'s lock and hold it until the answer is dropped. Refused at
    /// once, never waited for, when another process holds it.
    fn hold(&mut self, harp: &str) -> Result<Held, LockError>;
}

/// One file under a session's directory.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FileItem {
    /// Absolute path.
    pub path: String,
    /// Relative to the session's directory, slash-separated.
    pub rel: String,
    pub bytes: u64,
}

/// A session's files: its directory,
/// `<home>/projects/<project id>/sessions/<harp>/` ([`session_dir`]), and
/// the lock beside it ([`lock_path`]). No transcript file is among them (owner ruling
/// 87a).
///
/// Synchronous: file I/O through the file-system seam.
pub trait SessionFiles {
    /// When `harp`'s engine last wrote its native history: the newest mtime
    /// of a file under it (directories and symlinks are not the
    /// conversation). `None` when it holds nothing. The session's own
    /// capture is in its events (the session log's `last_captured`).
    fn last_active(&mut self, harp: &str) -> Result<Option<Timestamp>, Report>;

    /// Every regular file under `harp`'s directory that a remove could name,
    /// sorted by `rel`: the persisted members (native history and anything
    /// authored), never the ephemeral ones (the engine homes, the locks, the
    /// worktrees and the scratch).
    fn survey(&mut self, harp: &str) -> Result<Vec<FileItem>, Report>;

    /// The bytes of every regular file under `harp`'s session directory
    /// never following a link: what its removal frees (step 10b O2: the
    /// directory is taken into the ctxloom home's trash,
    /// then purged, never removed here). None there is 0.
    fn size(&mut self, harp: &str) -> Result<u64, Report>;

    /// Whether `harp`'s session directory is there. One that cannot be
    /// looked at counts as there: only a directory the filesystem says is
    /// gone is gone (a prune acts on that word alone).
    fn present(&mut self, harp: &str) -> bool;
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
