//! The site's one-station lock on a file: `<site home>/station/lock`, an OS `flock` (the
//! `file-lock` crate's, whole-file and per open file description, so two stations in one process
//! exclude each other too) taken at once or not at all and held for the station's life. The
//! kernel frees it when the holder dies, so a station killed outright frees the site at that
//! instant. The endpoint it publishes is written under the lock, so a file with no holder is a
//! dead station's.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use file_lock::{LockError, Locked};
use file_system::Fs;
use os::Mode;
use site_station::{SiteLock, StationError};

use super::shell::STATION_DIR;

/// The lock file's name.
const LOCK_FILE: &str = "lock";

/// Where the lock of the site at `home` is kept.
pub fn lock_path(home: &Path) -> PathBuf {
    home.join(STATION_DIR).join(LOCK_FILE)
}

/// The site's lock on its file.
pub struct FileSiteLock {
    fs: Arc<dyn Fs>,
    home: PathBuf,
    held: Option<Locked>,
}

impl FileSiteLock {
    pub fn new(fs: Arc<dyn Fs>, home: &Path) -> FileSiteLock {
        FileSiteLock {
            fs,
            home: home.to_path_buf(),
            held: None,
        }
    }
}

impl SiteLock for FileSiteLock {
    fn take(&mut self) -> Result<(), StationError> {
        if self.held.is_some() {
            return Ok(());
        }
        let path = lock_path(&self.home);
        if let Some(dir) = path.parent() {
            self.fs
                .create_dir_all(dir, Mode::from_bits(0o700))
                .map_err(|e| StationError::LockFailed {
                    reason: e.to_string(),
                })?;
        }
        match file_lock::lock_within(&*self.fs, &path, Duration::ZERO) {
            Ok(held) => {
                self.held = Some(held);
                Ok(())
            }
            Err(LockError::Timeout { .. }) => Err(StationError::SiteHeld),
            Err(other) => Err(StationError::LockFailed {
                reason: other.to_string(),
            }),
        }
    }
}

/// Whether a station holds the lock of the site at `home` now: the lock file is there and the
/// lock cannot be taken. The probe takes the lock for an instant when it is free, so a station
/// started in that instant is refused as held and starts again.
pub fn site_lock_held(fs: &Arc<dyn Fs>, home: &Path) -> bool {
    if !fs.exists(&lock_path(home)).unwrap_or(false) {
        return false;
    }
    FileSiteLock::new(Arc::clone(fs), home).take() == Err(StationError::SiteHeld)
}
