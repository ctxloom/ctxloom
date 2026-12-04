//! A directory refilled between "is it empty?" and its removal is not
//! deleted. The refill is forced, never raced: the file system handed to
//! `remove` drops a late file into the directory at the instant its removal is
//! attempted, so the removal sees a directory that is no longer empty whatever
//! the listing before it said.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use file_system::{Fs, Perms, Rooted};
use os::Mode;

use super::remove;

/// A file system that writes `late` just before the first removal of `dir`,
/// by either removal verb.
#[derive(Debug)]
struct Refilling {
    inner: Arc<Rooted>,
    dir: PathBuf,
    late: PathBuf,
    refilled: AtomicBool,
}

impl Refilling {
    fn before_removal_of(&self, path: &Path) {
        if path == self.dir && !self.refilled.swap(true, Ordering::SeqCst) {
            self.inner
                .write_atomic(&self.late, b"late", Perms::Exact(Mode::from_bits(0o644)))
                .expect("the late file is written");
        }
    }
}

impl Fs for Refilling {
    fn cwd(&self) -> Result<&Path, file_system::CwdError> {
        self.inner.cwd()
    }
    fn os(&self) -> &dyn os::Os {
        self.inner.os()
    }
    fn read(&self, path: &Path) -> std::io::Result<Vec<u8>> {
        self.inner.read(path)
    }
    fn read_to_string(&self, path: &Path) -> std::io::Result<String> {
        self.inner.read_to_string(path)
    }
    fn write_atomic(&self, path: &Path, bytes: &[u8], perms: Perms) -> std::io::Result<()> {
        self.inner.write_atomic(path, bytes, perms)
    }
    fn open(&self, path: &Path, how: file_system::Open) -> std::io::Result<std::fs::File> {
        self.inner.open(path, how)
    }
    fn create_dir_all(&self, path: &Path, mode: Mode) -> std::io::Result<()> {
        self.inner.create_dir_all(path, mode)
    }
    fn remove_file(&self, path: &Path) -> std::io::Result<()> {
        self.inner.remove_file(path)
    }
    fn remove_dir(&self, path: &Path) -> std::io::Result<()> {
        self.before_removal_of(path);
        self.inner.remove_dir(path)
    }
    fn remove_dir_all(&self, path: &Path) -> std::io::Result<()> {
        self.before_removal_of(path);
        self.inner.remove_dir_all(path)
    }
    fn rename(&self, from: &Path, to: &Path) -> std::io::Result<()> {
        self.inner.rename(from, to)
    }
    fn set_permissions(&self, path: &Path, mode: Mode) -> std::io::Result<()> {
        self.inner.set_permissions(path, mode)
    }
    fn read_dir(&self, path: &Path) -> std::io::Result<Vec<file_system::Entry>> {
        self.inner.read_dir(path)
    }
    fn metadata(&self, path: &Path) -> std::io::Result<file_system::Meta> {
        self.inner.metadata(path)
    }
    fn symlink_metadata(&self, path: &Path) -> std::io::Result<file_system::Meta> {
        self.inner.symlink_metadata(path)
    }
    fn exists(&self, path: &Path) -> std::io::Result<bool> {
        self.inner.exists(path)
    }
    fn canonicalize(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.inner.canonicalize(path)
    }
    fn symlink_dir(&self, target: &Path, link: &Path) -> std::io::Result<()> {
        self.inner.symlink_dir(target, link)
    }
    fn read_link(&self, link: &Path) -> std::io::Result<PathBuf> {
        self.inner.read_link(link)
    }
    fn make_temp_dir(&self, parent: &Path, prefix: &str) -> std::io::Result<PathBuf> {
        self.inner.make_temp_dir(parent, prefix)
    }
    fn real_path(&self, path: &Path) -> std::io::Result<PathBuf> {
        self.inner.real_path(path)
    }
    fn same_file(&self, file: &std::fs::File, path: &Path) -> std::io::Result<bool> {
        self.inner.same_file(file, path)
    }
}

// A file removed takes the directories it leaves empty. One that something
// refilled after the listing is left, with what it holds, and so is every
// directory above it.
#[test]
fn test_a_directory_refilled_before_its_removal_is_not_deleted_with_what_was_put_in_it() {
    let root = Arc::new(Rooted::temp().expect("a temporary root"));
    let dir = PathBuf::from("/project/a/b");
    let late = dir.join("late.md");
    let victim = dir.join("x");
    root.create_dir_all(&dir, Mode::DIR).unwrap();
    root.write_atomic(&victim, b"x", Perms::Exact(Mode::FILE))
        .unwrap();
    let fs = Refilling {
        inner: Arc::clone(&root),
        dir,
        late: late.clone(),
        refilled: AtomicBool::new(false),
    };
    remove(&fs, "/project", &victim).unwrap();
    assert_eq!(root.read(&late).ok(), Some(b"late".to_vec()));
    assert!(root.exists(Path::new("/project/a")).unwrap(), "a went");
}
