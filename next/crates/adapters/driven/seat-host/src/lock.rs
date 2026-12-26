use std::fs::File;
use std::io::{self, ErrorKind};
use std::sync::Arc;

use file_lock::LockError;
use file_system::{Fs, Open};
use os::LockKind;
use seat_ports::{Held, RunnerLock, SeatName, Taken};

use crate::{HostError, Places};

/// The runner lock as an operating system lock on a file of the seat's folder (`flock`): whoever holds it
/// lives, and the system lets go of it the moment its holder is gone, however it went. The agent that the
/// holder started does not inherit it: no descriptor crosses a start (`spawn`, and the files std opens, are
/// close-on-exec), so the agent living on keeps nothing locked.
///
/// The file is never removed: a lock on a file that is replaced locks nothing.
///
/// `is_held` and `wait_until_free` look by taking a shared lock for the moment of the look, so a taker that
/// tries in that very moment is told "another holds it" once without it being so `[inferred]`; the one
/// that takes the lock for good is always exactly one. (An open file description lock, which only looks,
/// is Linux's alone.)
#[derive(Clone, Debug)]
pub struct FileLocks {
    places: Places,
    fs: Arc<dyn Fs>,
}

impl FileLocks {
    pub fn new(places: Places, fs: Arc<dyn Fs>) -> FileLocks {
        FileLocks { places, fs }
    }

    fn unreadable(seat: &SeatName, e: impl ToString) -> Taken {
        Taken::Unreadable {
            seat: seat.clone(),
            ext_err_txt: e.to_string(),
        }
    }

    fn path(&self, seat: &SeatName) -> Result<std::path::PathBuf, HostError> {
        self.places.runner_lock(seat)
    }

    /// The lock file, opened to look at; none when the seat never had a runner.
    fn look(&self, seat: &SeatName) -> io::Result<Option<File>> {
        let path = self.path(seat).map_err(io::Error::other)?;
        match self.fs.open(&path, Open::Read) {
            Ok(file) => Ok(Some(file)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
}

impl RunnerLock for FileLocks {
    fn take(&self, seat: &SeatName) -> Result<Held, Taken> {
        let path = self.path(seat).map_err(|e| Self::unreadable(seat, e))?;
        let dir = self
            .places
            .seat_dir(seat)
            .map_err(|e| Self::unreadable(seat, e))?;
        self.places
            .make_dir(&*self.fs, &dir)
            .map_err(|e| Self::unreadable(seat, e))?;
        // Gives up at the first "held": a taker never waits.
        let held = |path: &std::path::Path| LockError::Timeout {
            path: path.display().to_string(),
            waited_ms: 0,
        };
        match file_lock::lock(&*self.fs, &path, &mut || Err(held(&path))) {
            Ok(locked) => Ok(Held::new(locked)),
            Err(LockError::Timeout { .. }) => Err(Taken::ByAnother { seat: seat.clone() }),
            Err(e) => Err(Self::unreadable(seat, e)),
        }
    }

    fn is_held(&self, seat: &SeatName) -> io::Result<bool> {
        let Some(file) = self.look(seat)? else {
            return Ok(false);
        };
        // Shared: held only for the look, and refused only by an exclusive holder.
        Ok(!self.fs.os().try_lock(&file, LockKind::Shared)?)
    }

    fn wait_until_free(&self, seat: &SeatName) -> io::Result<()> {
        match self.look(seat)? {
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
