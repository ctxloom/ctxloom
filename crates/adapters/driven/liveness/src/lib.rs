//! A session's liveness, asked of its lock. Go: `internal/shared/sessionlock`
//! (release/0.7).
//!
//! The signal is an EXCLUSIVE FILE LOCK that the session-owning process holds
//! on `<home>/projects/<project id>/locks/<harp>.lock` for as long as it runs,
//! INSIDE the session directory (`session_ports::lock_path`, step 10 U9: the
//! two move as one). A probe tries the lock:
//!
//! - it acquires it: the owner is DEAD, the kernel having released the lock
//!   however the owner ended (a kill, a crash, power loss): [`LockState::Free`];
//! - it fails: the owner is ALIVE: [`LockState::Held`];
//! - anything else (no lock file, an unreadable one, an error) is
//!   [`LockState::Unproven`], never read as free.
//!
//! A probe never creates a lock file (one it minted would be unlocked and
//! read as free on the next probe), and holds nothing past its answer.
//!
//! The run holds its session's lock for its life ([`SessionLock`], defect 1),
//! taken with the platform's `file-lock`, at once or not at all. A launch
//! lock ([`LaunchLocks`]) keeps two processes from launching one child at
//! once. Neither says whether a RUN is alive: that is its lease's (recorded
//! as facts, P5).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use coded_diagnostic::Report;
use file_system::{Fs, Kind, Open};
use os::LockKind;
use session_ports::{Held, Liveness, LockError, LockState, SessionLock};

/// Liveness over the lock files of one project's sessions.
pub struct LockFiles {
    fs: Arc<dyn Fs>,
    home: PathBuf,
    project_id: String,
}

impl LockFiles {
    /// The locks of project `project_id` under the ctxloom home `home`,
    /// read through `fs`.
    pub fn new(
        fs: Arc<dyn Fs>,
        home: impl Into<PathBuf>,
        project_id: impl Into<String>,
    ) -> LockFiles {
        LockFiles {
            fs,
            home: home.into(),
            project_id: project_id.into(),
        }
    }

    /// Where `harp`'s lock is, beside the sessions and in none of them:
    /// `<home>/projects/<project id>/locks/<harp>.lock`
    /// ([`session_ports::lock_path`]).
    pub fn path(&self, harp: &str) -> PathBuf {
        session_ports::lock_path(&self.home, &self.project_id, harp)
    }
}

impl Liveness for LockFiles {
    fn lock_state(&mut self, harp: &str) -> LockState {
        probe(&*self.fs, &self.path(harp))
    }
}

/// What the lock at `path` says, asked without holding it.
fn probe(fs: &dyn Fs, path: &Path) -> LockState {
    // Only a regular file is a lock; one a probe cannot see is no proof.
    if !fs.metadata(path).is_ok_and(|meta| meta.kind == Kind::File) {
        return LockState::Unproven;
    }
    // Read-only: a lock needs no write access, and the open never creates.
    let Ok(file) = fs.open(path, Open::Read) else {
        return LockState::Unproven;
    };
    // The lock taken is let go when `file` is dropped, with this answer.
    match fs.os().try_lock(&file, LockKind::Exclusive) {
        Ok(true) => LockState::Free,
        Ok(false) => LockState::Held,
        Err(_) => LockState::Unproven,
    }
}

/// Take the lock at `path`, at once or not at all: one another holds is
/// refused, never waited for.
fn take(fs: &dyn Fs, path: &Path) -> Result<file_lock::Locked, LockError> {
    let path_text = path.display().to_string();
    let mut once = move || -> Result<(), file_lock::LockError> {
        Err(file_lock::LockError::Timeout {
            path: path_text.clone(),
            waited_ms: 0,
        })
    };
    file_lock::lock(fs, path, &mut once).map_err(|e| match e {
        // The at-once pause above gives up at once: another holds it.
        file_lock::LockError::Timeout { .. } => LockError::Held(Report::of(&e)),
        _ => LockError::Failed(Report::of(&e)),
    })
}

/// The lock a run holds for its life (defect 1), taken with the platform's
/// `file-lock` (the one way every ctxloom binary takes a lock).
///
impl SessionLock for LockFiles {
    fn hold(&mut self, harp: &str) -> Result<Held, LockError> {
        take(&*self.fs, &self.path(harp)).map(Held::new)
    }
}

/// The session lock at a path a launch names (`Launch::session_lock`, chosen
/// by the daemon that knows the project's id), held by a process that does
/// not: whichever session it is asked for, it takes that one file.
pub struct LockAt {
    fs: Arc<dyn Fs>,
    path: PathBuf,
}

impl LockAt {
    /// The lock at `path`, taken through `fs`.
    pub fn new(fs: Arc<dyn Fs>, path: impl Into<PathBuf>) -> LockAt {
        LockAt {
            fs,
            path: path.into(),
        }
    }
}

impl SessionLock for LockAt {
    fn hold(&mut self, _harp: &str) -> Result<Held, LockError> {
        take(&*self.fs, &self.path).map(Held::new)
    }
}

/// Named locks under ctxloom's home (`<home>/runs/<name>.lock`, `home` being `~/.ctxloom` on a default install;
/// machine-local, so a refused launch leaves nothing in the project): what a
/// child's launch holds while it is made, so a second launch of one child is
/// refused. Mutual exclusion between processes, never liveness.
pub struct LaunchLocks {
    fs: Arc<dyn Fs>,
    home: PathBuf,
}

impl LaunchLocks {
    /// The launch locks under ctxloom's home `home`, through `fs`.
    pub fn new(fs: Arc<dyn Fs>, home: impl Into<PathBuf>) -> LaunchLocks {
        LaunchLocks {
            fs,
            home: home.into(),
        }
    }

    /// Where the lock `name` is.
    pub fn path(&self, name: &str) -> PathBuf {
        self.home.join("runs").join(format!("{name}.lock"))
    }
}

/// A launch lock held: its file is removed, then the lock let go, when it is
/// dropped (so it is only a dead holder's lock file that is ever left).
struct LaunchHeld {
    fs: Arc<dyn Fs>,
    path: PathBuf,
    locked: Option<file_lock::Locked>,
}

impl Drop for LaunchHeld {
    fn drop(&mut self) {
        // Removed while still held: no other taker can lock the file between
        // the two (a taker re-checks the file is still at its path).
        let _ = self.fs.remove_file(&self.path);
        drop(self.locked.take());
    }
}

impl run_ports::NamedLocks for LaunchLocks {
    fn hold_named(&self, name: &str) -> Result<run_ports::HeldLock, LockError> {
        let path = self.path(name);
        let locked = take(&*self.fs, &path)?;
        Ok(run_ports::HeldLock::new(
            path.display().to_string(),
            LaunchHeld {
                fs: Arc::clone(&self.fs),
                path,
                locked: Some(locked),
            },
        ))
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
