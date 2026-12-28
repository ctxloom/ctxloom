use std::fs::File;
use std::io::{self, ErrorKind};
use std::sync::Arc;

use file_lock::LockError;
use file_system::{Fs, Open};
use os::LockKind;
use worker_ports::{Held, Moment, Moments, NoMoments, RunnerLock, Taken, WorkerName};

use crate::{HostError, Places};

/// The runner lock as an operating system lock on a file of the worker's folder (`flock`): whoever holds it
/// lives, and the system lets go of it the moment its holder is gone, however it went. The agent that the
/// holder started does not inherit it: no descriptor crosses a start (`spawn`, and the files std opens, are
/// close-on-exec), so the agent living on keeps nothing locked.
///
/// The file is never removed: a lock on a file that is replaced locks nothing.
///
/// A look (`is_held`, `wait_until_free`) takes a shared lock for the moment of the look, and a taker is never
/// refused for it: refused the exclusive lock, `take` tries a shared one. Refused that too, an exclusive holder
/// exists: `ByAnother`. Granted, there were only lookers (or the holder has just gone): it lets go and tries the
/// exclusive one again, without sleeping. That ends: every round that goes on saw no exclusive holder, the lookers
/// that stand in the way hold for the length of one call and wait for nothing, and a holder that appears ends the
/// rounds at the next one.
#[derive(Clone)]
pub struct FileLocks {
    places: Places,
    fs: Arc<dyn Fs>,
    moments: Arc<dyn Moments>,
}

/// Reached each time a taker, refused the exclusive lock, finds only lookers and goes round again.
pub const RETRY: Moment = Moment::new("lock-retry");

impl FileLocks {
    pub fn new(places: Places, fs: Arc<dyn Fs>) -> FileLocks {
        FileLocks {
            places,
            fs,
            moments: Arc::new(NoMoments),
        }
    }

    /// The same, naming its moments to `moments` (a test's seam).
    pub fn with_moments(mut self, moments: Arc<dyn Moments>) -> FileLocks {
        self.moments = moments;
        self
    }

    fn unreadable(worker: &WorkerName, e: impl ToString) -> Taken {
        Taken::Unreadable {
            worker: worker.clone(),
            ext_err_txt: e.to_string(),
        }
    }

    fn path(&self, worker: &WorkerName) -> Result<std::path::PathBuf, HostError> {
        self.places.runner_lock(worker)
    }

    /// The lock file, opened to look at; none when the worker never had a runner.
    fn look(&self, worker: &WorkerName) -> io::Result<Option<File>> {
        let path = self.path(worker).map_err(io::Error::other)?;
        match self.fs.open(&path, Open::Read) {
            Ok(file) => Ok(Some(file)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
}

impl RunnerLock for FileLocks {
    fn take(&self, worker: &WorkerName) -> Result<Held, Taken> {
        let path = self.path(worker).map_err(|e| Self::unreadable(worker, e))?;
        let dir = self
            .places
            .worker_dir(worker)
            .map_err(|e| Self::unreadable(worker, e))?;
        self.places
            .make_dir(&*self.fs, &dir)
            .map_err(|e| Self::unreadable(worker, e))?;
        let held = |path: &std::path::Path| LockError::Timeout {
            path: path.display().to_string(),
            waited_ms: 0,
        };
        // Called each time the exclusive lock is refused: refused again for a shared one means an exclusive
        // holder, so give up; granted means there were only lookers (or the holder has just gone), so let go and
        // go round again.
        let mut pause = || {
            self.moments.reached(RETRY);
            let file = self
                .look(worker)
                .map_err(|e| LockError::Io {
                    path: path.display().to_string(),
                    detail: e.to_string(),
                })?
                .ok_or_else(|| held(&path))?;
            match self.fs.os().try_lock(&file, LockKind::Shared) {
                Ok(true) => Ok(()),
                Ok(false) => Err(held(&path)),
                Err(e) => Err(LockError::Io {
                    path: path.display().to_string(),
                    detail: e.to_string(),
                }),
            }
        };
        match file_lock::lock(&*self.fs, &path, &mut pause) {
            Ok(locked) => Ok(Held::new(locked)),
            Err(LockError::Timeout { .. }) => Err(Taken::ByAnother {
                worker: worker.clone(),
            }),
            Err(e) => Err(Self::unreadable(worker, e)),
        }
    }

    fn is_held(&self, worker: &WorkerName) -> io::Result<bool> {
        let Some(file) = self.look(worker)? else {
            return Ok(false);
        };
        // Shared: held only for the look, and refused only by an exclusive holder.
        Ok(!self.fs.os().try_lock(&file, LockKind::Shared)?)
    }

    fn wait_until_free(&self, worker: &WorkerName) -> io::Result<()> {
        match self.look(worker)? {
            Some(file) => block_until_shared(&file),
            None => Ok(()),
        }
    }
}

/// Takes a shared lock, waiting in the system for as long as an exclusive one is held, and lets it go.
#[cfg(unix)]
fn block_until_shared(file: &File) -> io::Result<()> {
    use std::os::fd::AsRawFd;
    loop {
        // SAFETY: the descriptor is open for as long as `file` is borrowed; flock reads nothing of ours.
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_SH) };
        if rc == 0 {
            return Ok(());
        }
        let e = io::Error::last_os_error();
        if e.kind() != ErrorKind::Interrupted {
            return Err(e);
        }
    }
}

#[cfg(not(unix))]
fn block_until_shared(_file: &File) -> io::Result<()> {
    Err(io::Error::new(
        ErrorKind::Unsupported,
        "waiting for a lock is not made for this system yet",
    ))
}

#[cfg(test)]
#[path = "lock.test.rs"]
mod tests;
