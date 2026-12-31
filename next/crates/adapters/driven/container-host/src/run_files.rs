//! The files of a run's proxy: a directory of their own that the proxy's box sees read-only. Written and read back here; what the files
//! must say is the adapter's.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use container_ports::{Placed, PlanFile, RunFiles, RuntimeError};
use file_system::{Fs, Perms};
use os::Mode;

/// Names a directory for each call of one process.
static PLACED: AtomicU64 = AtomicU64::new(0);

pub struct FileRunFiles {
    fs: Arc<dyn Fs>,
    /// Where the directories are made.
    root: PathBuf,
}

impl FileRunFiles {
    pub fn new(fs: Arc<dyn Fs>, root: PathBuf) -> FileRunFiles {
        FileRunFiles { fs, root }
    }
}

fn files_error(path: &Path, e: &std::io::Error) -> RuntimeError {
    RuntimeError::Files {
        path: path.display().to_string(),
        ext_err_txt: e.to_string(),
    }
}

/// A name that is a file's own and leads nowhere else.
fn plain(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', '\0'])
}

impl RunFiles for FileRunFiles {
    fn put(&self, owner: &str, files: &[PlanFile]) -> Result<Placed, RuntimeError> {
        let n = PLACED.fetch_add(1, Ordering::Relaxed);
        let dir = self
            .root
            .join(format!("{owner}-{}-{n}", std::process::id()));
        self.fs
            .create_dir_all(&dir, Mode::DIR)
            .map_err(|e| files_error(&dir, &e))?;
        let mut read_back = Vec::new();
        for file in files {
            let path = dir.join(&file.name);
            if !plain(&file.name) {
                return Err(files_error(
                    &path,
                    &std::io::Error::other("a name that is not a file's own"),
                ));
            }
            // Readable by the box, whoever it runs as; writable by nobody but this program.
            self.fs
                .write_atomic(&path, file.text.as_bytes(), Perms::Exact(Mode::FILE))
                .map_err(|e| files_error(&path, &e))?;
            let text = self
                .fs
                .read_to_string(&path)
                .map_err(|e| files_error(&path, &e))?;
            read_back.push(PlanFile {
                name: file.name.clone(),
                text,
            });
        }
        let real = self.fs.real_path(&dir).map_err(|e| files_error(&dir, &e))?;
        Ok(Placed {
            dir: real,
            read_back,
        })
    }

    fn drop_owned(&self, owner: &str) {
        if !plain(owner) {
            return;
        }
        let Ok(entries) = self.fs.read_dir(&self.root) else {
            return;
        };
        let prefix = format!("{owner}-");
        for entry in entries {
            if entry.name.to_string_lossy().starts_with(&prefix) {
                let _ = self.fs.remove_dir_all(&self.root.join(&entry.name));
            }
        }
    }

    fn drop_dir(&self, dir: &Path) -> Result<(), RuntimeError> {
        self.fs
            .remove_dir_all(dir)
            .map_err(|e| files_error(dir, &e))
    }
}

#[cfg(test)]
#[path = "run_files.test.rs"]
mod tests;
