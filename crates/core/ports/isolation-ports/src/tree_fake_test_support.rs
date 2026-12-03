//! A fake host tree for the planner's, the layers' and the spec's tests,
//! compiled only in tests and under `test-support` via `#[path]`. Every path not listed is absent; writing panics, so a
//! test that reaches `ensure_dir` or `ensure_marker` through the planner fails
//! (the planner writes nothing).

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use crate::{HostTree, TreeError, TreeKind};

#[derive(Default)]
pub struct FakeTree {
    kinds: BTreeMap<PathBuf, TreeKind>,
    files: BTreeMap<PathBuf, Vec<u8>>,
}

impl FakeTree {
    pub fn new() -> FakeTree {
        FakeTree::default()
    }

    /// A directory, and every ancestor of it that is not listed yet.
    pub fn dir(mut self, path: &str) -> FakeTree {
        let mut at = PathBuf::new();
        for component in Path::new(path).components() {
            at.push(component);
            self.kinds.entry(at.clone()).or_insert(TreeKind::Dir);
        }
        self
    }

    /// A regular file with `text`, its parents made directories.
    pub fn file(mut self, path: &str, text: &str) -> FakeTree {
        let parent = Path::new(path).parent().expect("a file has a parent");
        self = self.dir(&parent.display().to_string());
        self.kinds.insert(PathBuf::from(path), TreeKind::File);
        self.files
            .insert(PathBuf::from(path), text.as_bytes().to_vec());
        self
    }

    /// A link, its parents made directories.
    pub fn link(mut self, path: &str) -> FakeTree {
        let parent = Path::new(path).parent().expect("a link has a parent");
        self = self.dir(&parent.display().to_string());
        self.kinds.insert(PathBuf::from(path), TreeKind::Link);
        self
    }
}

impl HostTree for FakeTree {
    fn kind(&self, path: &Path) -> Result<Option<TreeKind>, TreeError> {
        Ok(self.kinds.get(path).copied())
    }
    fn entries(&self, dir: &Path) -> Result<Vec<(OsString, TreeKind)>, TreeError> {
        Ok(self
            .kinds
            .iter()
            .filter(|(p, _)| p.parent() == Some(dir))
            .filter_map(|(p, k)| p.file_name().map(|n| (n.to_os_string(), *k)))
            .collect())
    }
    fn read_small_file(&self, file: &Path) -> Result<Vec<u8>, TreeError> {
        self.files.get(file).cloned().ok_or_else(|| TreeError {
            path: file.display().to_string(),
            error: "no such file".to_string(),
        })
    }
    fn ensure_dir(&self, parent: &Path, name: &OsStr) -> Result<(), TreeError> {
        panic!("the planner wrote {}/{:?}", parent.display(), name)
    }
    fn ensure_marker(&self, parent: &Path, _id: &str) -> Result<(), TreeError> {
        panic!("the planner wrote a marker in {}", parent.display())
    }
}
