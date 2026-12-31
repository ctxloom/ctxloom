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

    /// The identity of this data directory: made once, in a file that only ctxloom writes, with the place of the directory it was made
    /// in. A copy of the directory (`cp -a`, a restored backup) has the file and not the place, and so makes an identity of its own: the
    /// owners of the first have no lock to say that they live in the copy, and its boxes are not the copy's to remove. A name made from
    /// the identity stands in each owner, so that what a box carries says whose it is. A directory that is moved is a new one to it
    /// (`[inferred]`: what was made before is then named and left, never removed).
    fn data_id(&self) -> Result<String, RuntimeError> {
        let path = self.dir.join("data-id");
        let fail = |e: std::io::Error| RuntimeError::Machine {
            what: "read the identity of the data directory".to_owned(),
            ext_err_txt: e.to_string(),
        };
        let here = self.place();
        // Whether a file is there, and the identity of this directory if it holds one.
        let read = |this: &FileOwners| match this.fs.read_to_string(&path) {
            Ok(text) => Ok((true, this.identity(&text, &here))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((false, None)),
            Err(e) => Err(fail(e)),
        };
        let (stale, known) = read(self)?;
        if let Some(id) = known {
            return Ok(id);
        }
        self.fs
            .create_dir_all(&self.dir, os::Mode::DIR)
            .map_err(fail)?;
        let made = uuid::Uuid::now_v7().simple().to_string();
        let staged = self.dir.join(format!("data-id.{made}"));
        self.fs
            .write_atomic(
                &staged,
                format!("{made}\n{here}\n").as_bytes(),
                file_system::Perms::Exact(os::Mode::FILE),
            )
            .map_err(fail)?;
        // What is there and is not this directory's (a copy's, or no identity at all) goes. Two commands that begin together make two
        // identities, the one that is first stays, and the other reads it.
        if stale {
            let _ = self.fs.remove_file(&path);
        }
        match self.fs.rename_noreplace(&staged, &path) {
            Ok(()) => Ok(made),
            Err(_) => {
                let _ = self.fs.remove_file(&staged);
                read(self)?.1.ok_or_else(|| {
                    fail(std::io::Error::other(
                        "the identity file is not an identity of this directory",
                    ))
                })
            }
        }
    }

    /// Where this directory is, as the system names it.
    fn place(&self) -> String {
        self.fs
            .real_path(&self.dir)
            .unwrap_or_else(|_| self.dir.clone())
            .display()
            .to_string()
    }

    /// The identity that `text` holds, if it was made in the directory at `here`.
    fn identity(&self, text: &str, here: &str) -> Option<String> {
        let mut lines = text.lines();
        let id = lines.next()?.trim();
        (valid(id) && lines.next() == Some(here)).then(|| id.to_owned())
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

    fn forget(&self, owner: &str) {
        if valid(owner) {
            // The lock is held by the caller's claim, which the unlink does not disturb: the file goes, the lock lasts as long as it is held.
            let _ = self.fs.remove_file(&self.lock_path(owner));
        }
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
