//! The owners of what a command makes: a lock file for each, held by the command until it ends, however it ends. A lock that nobody
//! holds is an owner that is gone; the system lets go of a lock when its process is killed, so no record of a process number has to be
//! trusted.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use container_ports::{Claim, Owners, RuntimeError};
use file_system::Fs;

/// What an owner's id may be made of: it names a file.
fn valid(owner: &str) -> bool {
    !owner.is_empty() && owner.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

pub struct FileOwners {
    fs: Arc<dyn Fs>,
    /// Where the lock files lie.
    dir: PathBuf,
}

impl FileOwners {
    pub fn new(fs: Arc<dyn Fs>, dir: PathBuf) -> FileOwners {
        FileOwners { fs, dir }
    }

    fn lock_path(&self, owner: &str) -> PathBuf {
        self.dir.join(format!("{owner}.lock"))
    }

    /// The identity of this data directory: made once, in a file that only ctxloom writes, and the same for as long as the directory
    /// lives wherever it is moved to. A name made from it stands in each owner, so that what a box carries says whose it is.
    fn data_id(&self) -> Result<String, RuntimeError> {
        let path = self.dir.join("data-id");
        let fail = |e: std::io::Error| RuntimeError::Machine {
            what: "read the identity of the data directory".to_owned(),
            ext_err_txt: e.to_string(),
        };
        match self.fs.read_to_string(&path) {
            Ok(text) if valid(text.trim()) => return Ok(text.trim().to_owned()),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(fail(e)),
        }
        self.fs
            .create_dir_all(&self.dir, os::Mode::DIR)
            .map_err(fail)?;
        let made = uuid::Uuid::now_v7().simple().to_string();
        let staged = self.dir.join(format!("data-id.{made}"));
        self.fs
            .write_atomic(
                &staged,
                made.as_bytes(),
                file_system::Perms::Exact(os::Mode::FILE),
            )
            .map_err(fail)?;
        // Two commands that begin together make two ids; the one that is first stays, and the other reads it.
        match self.fs.rename_noreplace(&staged, &path) {
            Ok(()) => Ok(made),
            Err(_) => {
                let _ = self.fs.remove_file(&staged);
                self.fs
                    .read_to_string(&path)
                    .map(|t| t.trim().to_owned())
                    .map_err(fail)
            }
        }
    }
}

impl Owners for FileOwners {
    fn claim(&self) -> Result<Claim, RuntimeError> {
        let id = format!(
            "ctxloom-{}-{}",
            self.data_id()?,
            uuid::Uuid::now_v7().simple()
        );
        let path = self.lock_path(&id);
        let held = file_lock::lock_within(self.fs.as_ref(), &path, Duration::from_secs(5))
            .map_err(|e| RuntimeError::Machine {
                what: "claim what the command makes".to_owned(),
                ext_err_txt: e.to_string(),
            })?;
        Ok(Claim::new(id, Box::new(held)))
    }

    fn mine(&self, owner: &str) -> bool {
        self.data_id()
            .is_ok_and(|id| owner.starts_with(&format!("ctxloom-{id}-")))
    }

    fn is_gone(&self, owner: &str) -> bool {
        if !valid(owner) {
            return true;
        }
        let path = self.lock_path(owner);
        if !exists(self.fs.as_ref(), &path) {
            return true;
        }
        // Held by a living process: not gone. Got: its process ended, and the file goes with the owner.
        match file_lock::lock_within(self.fs.as_ref(), &path, Duration::ZERO) {
            Ok(lock) => {
                let _ = self.fs.remove_file(&path);
                drop(lock);
                true
            }
            Err(_) => false,
        }
    }
}

fn exists(fs: &dyn Fs, path: &Path) -> bool {
    fs.metadata(path).is_ok()
}

#[cfg(test)]
#[path = "owners.test.rs"]
mod tests;
