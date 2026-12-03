//! The host tree over `Fs`: the one implementation of
//! `isolation_ports::HostTree`. Every read is by lstat and names a link, never
//! following one; the two writes make one directory level and the project
//! marker, each refusing a parent that is not a real directory.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::Path;
use std::sync::Arc;

use file_system::{Fs, Kind, Perms};
use isolation_ports::{HostTree, TreeError, TreeKind};
use os::Mode;

/// The project marker's file name, written by `ensure_marker`.
const MARKER: &str = "project-id";

/// The host tree over a filesystem.
pub struct FsHostTree {
    fs: Arc<dyn Fs>,
}

impl FsHostTree {
    pub fn over(fs: Arc<dyn Fs>) -> FsHostTree {
        FsHostTree { fs }
    }
}

fn kind_of(kind: Kind) -> TreeKind {
    match kind {
        Kind::File => TreeKind::File,
        Kind::Dir => TreeKind::Dir,
        Kind::Symlink => TreeKind::Link,
        Kind::Other => TreeKind::Other,
    }
}

fn failed(path: &Path, error: impl std::fmt::Display) -> TreeError {
    TreeError {
        path: path.display().to_string(),
        error: error.to_string(),
    }
}

impl FsHostTree {
    fn require_real_dir(&self, dir: &Path) -> Result<(), TreeError> {
        match self.kind(dir)? {
            Some(TreeKind::Dir) => Ok(()),
            _ => Err(failed(dir, "not a real directory")),
        }
    }
}

impl HostTree for FsHostTree {
    fn kind(&self, path: &Path) -> Result<Option<TreeKind>, TreeError> {
        match self.fs.symlink_metadata(path) {
            Ok(meta) => Ok(Some(kind_of(meta.kind))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(failed(path, e)),
        }
    }

    fn entries(&self, dir: &Path) -> Result<Vec<(OsString, TreeKind)>, TreeError> {
        let entries = self.fs.read_dir(dir).map_err(|e| failed(dir, e))?;
        Ok(entries
            .into_iter()
            .map(|e| (e.name, kind_of(e.kind)))
            .collect())
    }

    fn read_small_file(&self, file: &Path) -> Result<Vec<u8>, TreeError> {
        match self.kind(file)? {
            Some(TreeKind::File) => self.fs.read(file).map_err(|e| failed(file, e)),
            _ => Err(failed(file, "not a regular file")),
        }
    }

    fn ensure_dir(&self, parent: &Path, name: &OsStr) -> Result<(), TreeError> {
        self.require_real_dir(parent)?;
        let leaf = parent.join(name);
        self.fs
            .create_dir_all(&leaf, Mode::from_bits(0o755))
            .map_err(|e| failed(&leaf, e))
    }

    fn ensure_marker(&self, parent: &Path, id: &str) -> Result<(), TreeError> {
        self.require_real_dir(parent)?;
        let marker = parent.join(MARKER);
        self.fs
            .write_atomic(&marker, id.as_bytes(), Perms::Exact(Mode::from_bits(0o644)))
            .map_err(|e| failed(&marker, e))?;
        match self.read_small_file(&marker)? {
            found if found == id.as_bytes() => Ok(()),
            _ => Err(failed(
                &marker,
                "the marker does not hold the id just written",
            )),
        }
    }
}

#[cfg(test)]
#[path = "host_tree.test.rs"]
mod tests;
