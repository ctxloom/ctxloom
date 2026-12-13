//! The atomic operations on ctxloom's trees (step 10b U8; S50, D3(a), D4,
//! L12), over the file-system seam. A tree is named by its directory (its
//! `.ctxloom`); every path is below it.
//!
//! - A file is written under `state/staging/<request id>/` and renamed over
//!   its target; nothing temporary is ever beside the target.
//! - A new directory is built whole there, then renamed in with NOREPLACE:
//!   one that appeared meanwhile is left as it was (`Exists`). The tree
//!   itself made whole (its root, `""`: a first init's `.ctxloom`, step 10c
//!   U6) cannot be staged inside itself: it alone is built BESIDE it, under
//!   `<tree>.staging/<request id>/`, then renamed in the same way; that
//!   staging is swept with the tree's.
//! - A removal is one rename into `state/trash/<request id>/<path>`.
//! - A move is one NOREPLACE rename, within the tree or into another
//!   (its target below that tree's directory; QUESTIONS 1(a)).
//! - Each rename's directories are synced after it (both, when it moves
//!   between two), and a purged slot's trash directory after the purge.
//!
//! A path that is not plain (absolute, climbing, empty) or that goes
//! through a link inside the tree is refused before anything is touched.
//! A filesystem with no NOREPLACE rename fails
//! the operation (D4), exit 32.

use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use ctxloom_ports::{
    is_plain_relative, Base, Failure, Operated, Operation, Operations, Point, Put, WriteHold,
    LOCK_DIR, STAGING_DIR, TRASH_DIR, WRITE_LOCK,
};
use file_system::{Fs, Kind, Perms};
use os::Mode;
use sha2::{Digest, Sha256};

use crate::error::ContentError;
use crate::join_rel;

/// Where the tree `tree` is staged when it is made whole (step 10c U6):
/// beside it, `<tree>.staging`, never inside the directory it creates.
fn beside(tree: &Path) -> PathBuf {
    let mut name = tree.file_name().unwrap_or_default().to_os_string();
    name.push(".staging");
    tree.with_file_name(name)
}

/// The atomic operations, on a filesystem.
pub struct TreeOperations {
    fs: Arc<dyn Fs>,
}

impl TreeOperations {
    pub fn new(fs: Arc<dyn Fs>) -> TreeOperations {
        TreeOperations { fs }
    }

    /// `rel` below `tree`, refused unless it is a plain path that goes
    /// through no link inside the tree (its own last step may be one).
    fn inside(&self, tree: &Path, rel: &str) -> Result<PathBuf, Failure> {
        let bad = || -> Failure {
            Box::new(ContentError::BadPath {
                path: rel.to_string(),
            })
        };
        if !is_plain_relative(rel) || rel.contains('\0') {
            return Err(bad());
        }
        let parts: Vec<&str> = rel.split('/').collect();
        let mut here = tree.to_path_buf();
        for part in &parts[..parts.len() - 1] {
            here.push(part);
            match self.fs.symlink_metadata(&here) {
                Ok(meta) if meta.kind == Kind::Symlink => return Err(bad()),
                Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                Err(e) => return Err(failed_at(ContentError::list_dir, &here, &e)),
                Ok(_) => {}
            }
        }
        Ok(join_rel(tree, rel))
    }

    /// `rel` (a path below `tree`, `state/staging`) refused when `state/` or
    /// any step of it is a link (review 9): a cloned repository's
    /// `state -> /elsewhere` would make ctxloom create and remove files
    /// there. A step not there is fine; the last step is judged too.
    fn state_clear(&self, tree: &Path, rel: &str) -> Result<(), Failure> {
        let mut here = tree.to_path_buf();
        for part in rel.split('/') {
            here.push(part);
            match self.fs.symlink_metadata(&here) {
                Ok(meta) if meta.kind == Kind::Symlink => {
                    return Err(Box::new(ContentError::StateLink {
                        path: here.display().to_string(),
                    }))
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => break,
                Err(e) => return Err(failed_at(ContentError::list_dir, &here, &e)),
                Ok(_) => {}
            }
        }
        Ok(())
    }

    /// `<tree>.staging` refused when it is a link (a first init's tree is
    /// built there).
    fn beside_clear(&self, tree: &Path) -> Result<(), Failure> {
        let at = beside(tree);
        match self.fs.symlink_metadata(&at) {
            Ok(meta) if meta.kind == Kind::Symlink => Err(Box::new(ContentError::StateLink {
                path: at.display().to_string(),
            })),
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                Err(failed_at(ContentError::list_dir, &at, &e))
            }
            _ => Ok(()),
        }
    }

    /// The request's own directory below `under` (its staging, its trash
    /// slot), refused unless the id is one plain name and `under` goes
    /// through no link.
    fn of_request(&self, tree: &Path, under: &str, request_id: &str) -> Result<PathBuf, Failure> {
        if !is_plain_relative(request_id) || request_id.contains('/') {
            return Err(Box::new(ContentError::BadRequest {
                request_id: request_id.to_string(),
            }));
        }
        self.state_clear(tree, under)?;
        Ok(join_rel(tree, under).join(request_id))
    }

    fn exists(&self, path: &Path) -> Result<bool, Failure> {
        match self.fs.symlink_metadata(path) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(failed_at(ContentError::list_dir, path, &e)),
        }
    }

    fn make_dirs(&self, dir: &Path) -> Result<(), Failure> {
        self.fs
            .create_dir_all(dir, Mode::from_bits(0o755))
            .map_err(|e| failed_at(ContentError::make_dir, dir, &e))
    }

    fn remove_all(&self, path: &Path) -> Result<(), Failure> {
        match self.fs.remove_dir_all(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                Err(failed_at(ContentError::remove_path, path, &e))
            }
            _ => Ok(()),
        }
    }

    fn write(&self, path: &Path, put: &Put) -> Result<(), Failure> {
        if let Some(parent) = path.parent() {
            self.make_dirs(parent)?;
        }
        let mode = Mode::from_bits(if put.executable { 0o755 } else { 0o644 });
        self.fs
            .write_atomic(path, &put.bytes, Perms::Exact(mode))
            .map_err(|e| failed_at(ContentError::write_file, path, &e))
    }

    /// A fresh staging for the request: an earlier try's dropped.
    fn staging(&self, tree: &Path, request_id: &str) -> Result<PathBuf, Failure> {
        self.fresh(&self.of_request(tree, STAGING_DIR, request_id)?)
    }

    /// `dir` removed when nothing is left in it (another request's staging
    /// is never touched); none there is done.
    fn drop_if_empty(&self, dir: &Path) -> Result<(), Failure> {
        match self.fs.remove_dir(dir) {
            Ok(()) => Ok(()),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty
                ) =>
            {
                Ok(())
            }
            Err(e) => Err(failed_at(ContentError::remove_path, dir, &e)),
        }
    }

    /// The requests' directories in `dir`, each but those named in `live`
    /// removed; `dir` itself removed when nothing is left in it. None there
    /// is done.
    fn remove_requests(&self, dir: &Path, live: &[String]) -> Result<(), Failure> {
        let entries = match self.fs.read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(failed_at(ContentError::list_dir, dir, &e)),
        };
        for entry in entries {
            let name = entry.name.to_string_lossy().into_owned();
            if !live.contains(&name) {
                self.remove_all(&dir.join(&entry.name))?;
            }
        }
        self.drop_if_empty(dir)
    }

    /// `dir` made afresh: what an earlier try left there dropped.
    fn fresh(&self, dir: &Path) -> Result<PathBuf, Failure> {
        self.remove_all(dir)?;
        self.make_dirs(dir)?;
        Ok(dir.to_path_buf())
    }

    /// `dir`'s entries made durable (`Fs::sync_dir`: fsync on unix,
    /// nothing on Windows).
    fn sync(&self, dir: &Path) -> Result<(), Failure> {
        self.fs
            .sync_dir(dir)
            .map_err(|e| failed_at(ContentError::sync_dir, dir, &e))
    }

    /// The trash slot removed whole, and the trash directory synced, so a
    /// power loss cannot bring back a slot the record dropped. A slot not
    /// there (a retry, a tree with no trash) is done and syncs nothing.
    fn purge(&self, slot: &Path) -> Result<(), Failure> {
        match self.fs.remove_dir_all(slot) {
            Ok(()) => self.sync(slot.parent().unwrap_or(slot)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(failed_at(ContentError::remove_path, slot, &e)),
        }
    }

    /// `to`'s directory made and `from` renamed there (NOREPLACE unless
    /// `replace`): whether it was renamed, false when something is at `to`.
    /// Once renamed, `to`'s directory is synced, then `from`'s when it is
    /// another, so a power loss cannot undo a rename the record holds done.
    fn rename(&self, from: &Path, to: &Path, replace: bool) -> Result<bool, Failure> {
        let dir = to.parent().unwrap_or(to);
        self.make_dirs(dir)?;
        let renamed = if replace {
            self.fs.rename(from, to)
        } else {
            self.fs.rename_noreplace(from, to)
        };
        match renamed {
            Ok(()) => {}
            Err(e) if !replace && e.kind() == io::ErrorKind::AlreadyExists => return Ok(false),
            Err(e) => {
                return Err(Box::new(ContentError::Rename {
                    from: from.display().to_string(),
                    to: to.display().to_string(),
                    detail: e.to_string(),
                }))
            }
        }
        self.sync(dir)?;
        let source = from.parent().unwrap_or(from);
        if source != dir {
            self.sync(source)?;
        }
        Ok(true)
    }

    fn replace(
        &self,
        tree: &Path,
        request_id: &str,
        (put, base_oid, new_oid): (&Put, &str, &str),
        at: &dyn Fn(Point),
    ) -> Result<Operated, Failure> {
        let target = self.inside(tree, &put.path)?;
        let writes = content_id(&put.bytes);
        if writes != new_oid {
            return Err(Box::new(ContentError::NotPlanned {
                path: put.path.clone(),
                expected: new_oid.to_string(),
                found: writes,
            }));
        }
        // The compare and the rename are one step under the target's
        // sidecar lock: nothing this daemon writes to the path can land
        // between them.
        let _locked = self.locked(tree, &put.path)?;
        let found = self.oid_at(&target)?;
        if found == new_oid {
            // Made already, by an earlier try of this request.
            return Ok(Operated::Done);
        }
        if found != base_oid {
            return Ok(stale(&put.path, base_oid, &found));
        }
        let staging = self.staging(tree, request_id)?;
        let staged = staging.join(leaf(&put.path));
        self.write(&staged, put)?;
        at(Point::Staged);
        self.rename(&staged, &target, true)?;
        self.remove_all(&staging)?;
        Ok(Operated::Done)
    }

    fn create_dir(
        &self,
        tree: &Path,
        request_id: &str,
        (path, files): (&str, &[Put]),
        at: &dyn Fn(Point),
    ) -> Result<Operated, Failure> {
        for put in files {
            if !is_plain_relative(&put.path) || put.path.contains('\0') {
                return Err(Box::new(ContentError::BadPath {
                    path: format!("{path}/{}", put.path),
                }));
            }
        }
        // The tree's root: staged beside it (step 10c U6).
        let (target, staging, staged) = if path.is_empty() {
            if !is_plain_relative(request_id) || request_id.contains('/') {
                return Err(Box::new(ContentError::BadRequest {
                    request_id: request_id.to_string(),
                }));
            }
            self.beside_clear(tree)?;
            let staging = self.fresh(&beside(tree).join(request_id))?;
            (tree.to_path_buf(), staging.clone(), staging)
        } else {
            let target = self.inside(tree, path)?;
            let staging = self.staging(tree, request_id)?;
            let staged = staging.join(leaf(path));
            (target, staging, staged)
        };
        self.make_dirs(&staged)?;
        for put in files {
            self.write(&join_rel(&staged, &put.path), put)?;
        }
        at(Point::Staged);
        let renamed = self.rename(&staged, &target, false)?;
        self.remove_all(&staging)?;
        if path.is_empty() {
            self.drop_if_empty(&beside(tree))?;
        }
        Ok(if renamed {
            Operated::Done
        } else {
            Operated::Exists {
                path: path.to_string(),
            }
        })
    }

    fn trash(
        &self,
        tree: &Path,
        request_id: &str,
        (path, bases): (&str, Option<&[Base]>),
        at: &dyn Fn(Point),
    ) -> Result<Operated, Failure> {
        let source = self.inside(tree, path)?;
        let slot = join_rel(&self.of_request(tree, TRASH_DIR, request_id)?, path);
        let _locked = self.locked(tree, path)?;
        if !self.exists(&source)? {
            // Retried after its rename: what it took is in its slot.
            return Ok(if self.exists(&slot)? {
                Operated::Done
            } else {
                Operated::Missing {
                    path: path.to_string(),
                }
            });
        }
        if let Some(stale) = bases
            .map(|bases| self.changed_since(&source, path, bases))
            .transpose()?
            .flatten()
        {
            return Ok(stale);
        }
        if !self.rename(&source, &slot, false)? {
            return Err(Box::new(ContentError::Rename {
                from: source.display().to_string(),
                to: slot.display().to_string(),
                detail: "the trash slot already holds this path".to_string(),
            }));
        }
        at(Point::Trashed);
        Ok(Operated::Done)
    }

    fn move_path(
        &self,
        tree: &Path,
        (from, to): (&str, &str),
        into: Option<&Path>,
        bases: &[Base],
    ) -> Result<Operated, Failure> {
        let source = self.inside(tree, from)?;
        let target = self.inside(into.unwrap_or(tree), to)?;
        let _locked = self.locked(tree, from)?;
        if !self.exists(&source)? {
            // Retried after its rename: it is at its target.
            return Ok(if self.exists(&target)? {
                Operated::Done
            } else {
                Operated::Missing {
                    path: from.to_string(),
                }
            });
        }
        if let Some(stale) = self.changed_since(&source, from, bases)? {
            return Ok(stale);
        }
        Ok(if self.rename(&source, &target, false)? {
            Operated::Done
        } else {
            Operated::Exists {
                path: to.to_string(),
            }
        })
    }

    /// Every file at or below `source` (whose path in its tree is `rel`),
    /// each with its content id, in path order; a link is not followed and
    /// not listed, as the library's own scan sees a tree.
    fn files_at(&self, source: &Path, rel: &str) -> Result<Vec<Base>, Failure> {
        let meta = match self.fs.symlink_metadata(source) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(failed_at(ContentError::list_dir, source, &e)),
        };
        match meta.kind {
            Kind::File => Ok(vec![Base {
                path: rel.to_string(),
                oid: self.oid_at(source)?,
            }]),
            Kind::Dir => {
                let mut entries = self
                    .fs
                    .read_dir(source)
                    .map_err(|e| failed_at(ContentError::list_dir, source, &e))?;
                entries.sort_by(|a, b| a.name.cmp(&b.name));
                let mut found = Vec::new();
                for entry in entries {
                    let name = entry.name.to_string_lossy().into_owned();
                    found.extend(self.files_at(&source.join(&name), &format!("{rel}/{name}"))?);
                }
                Ok(found)
            }
            _ => Ok(Vec::new()),
        }
    }

    /// The refusal where the files at `source` are not exactly `bases`.
    fn changed_since(
        &self,
        source: &Path,
        rel: &str,
        bases: &[Base],
    ) -> Result<Option<Operated>, Failure> {
        let mut expected = bases.to_vec();
        expected.sort_by(|a, b| a.path.cmp(&b.path));
        let found = self.files_at(source, rel)?;
        if found == expected {
            return Ok(None);
        }
        Ok(Some(stale(rel, &etag_of(&expected), &etag_of(&found))))
    }

    /// The content id of the file at `path`; empty where none is.
    fn oid_at(&self, path: &Path) -> Result<String, Failure> {
        match self.fs.read(path) {
            Ok(bytes) => Ok(content_id(&bytes)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(String::new()),
            Err(e) => Err(Box::new(ContentError::ReadFile {
                path: path.display().to_string(),
                detail: e.to_string(),
            })),
        }
    }

    /// The target's sidecar lock, taken (waiting as long as a lock is
    /// waited for) and held until the guard drops.
    fn locked(&self, tree: &Path, rel: &str) -> Result<file_lock::Locked, Failure> {
        self.state_clear(tree, LOCK_DIR)?;
        file_lock::lock_within(&*self.fs, &self.lock_path(tree, rel), file_lock::LOCK_WAIT).map_err(
            |e| {
                Box::new(ContentError::Lock {
                    path: rel.to_string(),
                    detail: e.to_string(),
                }) as Failure
            },
        )
    }
}

/// The refusal that what is at `path` is not what the plan read.
fn stale(path: &str, expected: &str, found: &str) -> Operated {
    Operated::Stale {
        path: path.to_string(),
        expected: expected.to_string(),
        found: found.to_string(),
    }
}

/// The etag of a set of files, as the library's record names it
/// (`library_tree::etag_of`): the one file's own id when it is the set and
/// was there, else the digest of each path, NUL, id and newline in path
/// order.
fn etag_of(files: &[Base]) -> String {
    match files {
        [one] if !one.oid.is_empty() => one.oid.clone(),
        _ => {
            let mut lines = Sha256::new();
            for file in files {
                lines.update(file.path.as_bytes());
                lines.update(b"\0");
                lines.update(file.oid.as_bytes());
                lines.update(b"\n");
            }
            hex::encode(lines.finalize())
        }
    }
}

/// The last step of a `/`-separated path.
impl TreeOperations {
    /// Another tool's file (step 10c U10): written whole, atomically
    /// beside it, its directories made; or removed, with each directory
    /// that leaves empty below `keep`. Done already is done.
    fn outside(
        &self,
        path: &Path,
        bytes: Option<&[u8]>,
        executable: bool,
        keep: &Path,
    ) -> Result<Operated, Failure> {
        if !path.is_absolute() {
            return Err(Box::new(ContentError::BadPath {
                path: path.display().to_string(),
            }));
        }
        let Some(bytes) = bytes else {
            // A removal reaches only what is below the directory it keeps:
            // that directory named, absolute, and the path lexically inside
            // it with no `..` to climb out.
            let contained = keep.is_absolute()
                && path.starts_with(keep)
                && !path.components().any(|c| c == Component::ParentDir);
            if !contained {
                return Err(Box::new(ContentError::BadPath {
                    path: path.display().to_string(),
                }));
            }
            match self.fs.remove_file(path) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    return Err(failed_at(ContentError::write_file, path, &e))
                }
                _ => {}
            }
            let mut dir = path.parent();
            while let Some(here) = dir.filter(|here| *here != keep && here.starts_with(keep)) {
                // `remove_dir` removes only a directory that is empty at the
                // instant of the removal; a listing before it could be stale.
                if self.fs.remove_dir(here).is_err() {
                    break;
                }
                dir = here.parent();
            }
            return Ok(Operated::Done);
        };
        if let Some(dir) = path.parent() {
            self.make_dirs(dir)?;
        }
        let perms = if executable {
            Perms::Exact(Mode::from_bits(0o755))
        } else {
            Perms::KeepOr(Mode::FILE)
        };
        self.fs
            .write_atomic(path, bytes, perms)
            .map_err(|e| failed_at(ContentError::write_file, path, &e))?;
        Ok(Operated::Done)
    }
}

fn leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn failed_at(make: fn(String, String) -> ContentError, path: &Path, error: &io::Error) -> Failure {
    Box::new(make(path.display().to_string(), error.to_string()))
}

/// The content id of `bytes`: the SHA-256 in hex, the id the library's
/// record keys every file by (`library_tree::content_id`; the pair is held
/// together by the daemon's tests, this adapter not depending on a domain).
pub(crate) fn content_id(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

impl TreeOperations {
    /// The sidecar lock of the path `rel` of `tree`: a file of its own below
    /// the tree's `state/`, named by the path, so it outlives every rename
    /// of the target.
    pub(crate) fn lock_path(&self, tree: &Path, rel: &str) -> PathBuf {
        join_rel(tree, LOCK_DIR).join(content_id(rel.as_bytes()))
    }
}

impl Operations for TreeOperations {
    // `flock`, never `fcntl`: the lock belongs to the open file description,
    // so two requests inside one daemon exclude each other, and the kernel
    // frees it when its holder dies.
    fn hold(&self, tree: &str) -> Result<WriteHold, Failure> {
        let tree = Path::new(tree);
        self.state_clear(tree, LOCK_DIR)?;
        let lock = join_rel(tree, WRITE_LOCK);
        file_lock::lock_within(&*self.fs, &lock, file_lock::LOCK_WAIT)
            .map(WriteHold::over)
            .map_err(|e| {
                Box::new(ContentError::Lock {
                    path: WRITE_LOCK.to_string(),
                    detail: e.to_string(),
                }) as Failure
            })
    }

    fn operate(
        &self,
        tree: &str,
        request_id: &str,
        operation: &Operation,
        at: &dyn Fn(Point),
    ) -> Result<Operated, Failure> {
        let tree = Path::new(tree);
        match operation {
            Operation::Replace {
                put,
                base_oid,
                new_oid,
            } => self.replace(tree, request_id, (put, base_oid, new_oid), at),
            Operation::CreateDir { path, files } => {
                self.create_dir(tree, request_id, (path, files), at)
            }
            Operation::Trash { path, bases } => {
                self.trash(tree, request_id, (path, bases.as_deref()), at)
            }
            Operation::Move {
                from,
                to,
                into,
                bases,
            } => {
                self.of_request(tree, TRASH_DIR, request_id)?;
                self.move_path(tree, (from, to), into.as_deref().map(Path::new), bases)
            }
            Operation::Purge => {
                self.purge(&self.of_request(tree, TRASH_DIR, request_id)?)?;
                Ok(Operated::Done)
            }
            Operation::Outside {
                path,
                bytes,
                executable,
                keep,
            } => self.outside(
                Path::new(path),
                bytes.as_deref(),
                *executable,
                Path::new(keep),
            ),
        }
    }

    fn sweep_staging(&self, tree: &str, live: &[String]) -> Result<(), Failure> {
        let tree = Path::new(tree);
        self.state_clear(tree, STAGING_DIR)?;
        self.beside_clear(tree)?;
        self.remove_requests(&join_rel(tree, STAGING_DIR), live)?;
        self.remove_requests(&beside(tree), live)
    }

    fn purge_slot(&self, tree: &str, request_id: &str) -> Result<(), Failure> {
        self.purge(&self.of_request(Path::new(tree), TRASH_DIR, request_id)?)
    }
}

#[cfg(test)]
#[path = "operations.test.rs"]
mod tests;

#[cfg(test)]
#[path = "operations_refill.test.rs"]
mod refill_tests;

#[cfg(all(test, unix))]
#[path = "operations_hold.test.rs"]
mod hold_tests;
