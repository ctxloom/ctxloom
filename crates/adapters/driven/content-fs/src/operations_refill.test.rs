//! A directory refilled between "is it empty?" and its removal is not
//! deleted. The refill is forced, never raced: the file system handed to the
//! operations drops a late file into the directory at the instant its removal
//! is attempted, so the removal sees a directory that is no longer empty
//! whatever the listing before it said.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use ctxloom_ports::{Operated, Operation, Operations, Put};
use file_system::{Fs, Perms, Rooted};
use os::Mode;

use super::TreeOperations;

const REQUEST: &str = "01a1ecdd-5f31-75fa-8782-789facb7078e";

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

fn tree() -> String {
    os::host().flavor().from_top("/proj/.ctxloom")
}

/// `rel` below the project (the tree's parent).
fn in_project(rel: &str) -> PathBuf {
    rel.split('/').fold(
        PathBuf::from(tree()).parent().unwrap().to_path_buf(),
        |path, step| path.join(step),
    )
}

/// Operations over a temporary root whose removal of `dir` is preceded by a
/// write of `late`.
fn refilled_at(dir: PathBuf, late: PathBuf) -> (Arc<Rooted>, TreeOperations) {
    let root = Arc::new(Rooted::temp().expect("a temporary root"));
    root.create_dir_all(Path::new(&tree()), Mode::from_bits(0o755))
        .unwrap();
    let fs = Arc::new(Refilling {
        inner: Arc::clone(&root),
        dir,
        late,
        refilled: AtomicBool::new(false),
    });
    (root, TreeOperations::new(fs))
}

fn outside(rel: &str, bytes: Option<&[u8]>) -> Operation {
    Operation::Outside {
        path: in_project(rel).display().to_string(),
        bytes: bytes.map(<[u8]>::to_vec),
        executable: false,
        keep: in_project("").display().to_string(),
    }
}

fn run(ops: &TreeOperations, operation: &Operation) -> Operated {
    ops.operate(&tree(), REQUEST, operation, &|_| {})
        .map_err(|e| e.to_string())
        .expect("the operation")
}

// Another tool's file removed takes the directories it leaves empty. One
// that something refilled after the listing is left, with what it holds, and
// so is everything above it.
#[test]
fn a_directory_refilled_before_its_removal_is_not_deleted_with_what_was_put_in_it() {
    let late = in_project("a/b/late.md");
    let (root, ops) = refilled_at(in_project("a/b"), late.clone());
    run(&ops, &outside("a/b/settings.json", Some(b"{}")));
    assert_eq!(
        run(&ops, &outside("a/b/settings.json", None)),
        Operated::Done
    );
    assert_eq!(root.read(&late).ok(), Some(b"late".to_vec()));
    assert!(root.exists(&in_project("a")).unwrap(), "a went");
}

// A tree made whole is built beside its final place; the directory beside it
// goes when nothing is left in it. Another request's staging put there after
// the listing keeps it.
#[test]
fn a_staging_directory_refilled_before_its_removal_keeps_the_other_requests_staging() {
    let beside = PathBuf::from(os::host().flavor().from_top("/proj/.ctxloom.staging"));
    let late = beside.join("other-request.txt");
    let (root, ops) = refilled_at(beside.clone(), late.clone());
    root.remove_dir_all(Path::new(&tree())).unwrap();
    let created = Operation::CreateDir {
        path: String::new(),
        files: vec![Put::file("config.yaml", "schema_version: 9\n")],
    };
    assert_eq!(run(&ops, &created), Operated::Done);
    assert_eq!(root.read(&late).ok(), Some(b"late".to_vec()));
}
