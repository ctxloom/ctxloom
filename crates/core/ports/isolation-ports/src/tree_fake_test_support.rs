//! A fake host tree for the planner's, the layers', the ensure step's and the
//! spec's tests, compiled only in tests and under `test-support` via
//! `#[path]`. Every path not listed is absent. By default a write panics, so a
//! test that reaches `ensure_dir` or `ensure_marker` through the planner fails
//! (the planner writes nothing); [`FakeTree::writable`] allows `ensure_dir`.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::{HostTree, TreeError, TreeKind};

/// How a writable fake answers a create.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OnCreate {
    /// Make the directory.
    #[default]
    Make,
    /// A link appears at the leaf, as if a container raced the launch.
    PlantLink,
    /// The create fails.
    Fail,
}

#[derive(Default)]
pub struct FakeTree {
    kinds: Mutex<BTreeMap<PathBuf, TreeKind>>,
    files: BTreeMap<PathBuf, Vec<u8>>,
    writable: Option<OnCreate>,
    made: Mutex<Vec<PathBuf>>,
}

impl FakeTree {
    pub fn new() -> FakeTree {
        FakeTree::default()
    }

    /// A tree that lets `ensure_dir` through, and how a create answers.
    pub fn writable(mut self, on_create: OnCreate) -> FakeTree {
        self.writable = Some(on_create);
        self
    }

    /// The leaves `ensure_dir` made, in order.
    pub fn made(&self) -> Vec<PathBuf> {
        self.made.lock().expect("made").clone()
    }

    fn kinds_mut(&mut self) -> &mut BTreeMap<PathBuf, TreeKind> {
        self.kinds.get_mut().expect("kinds")
    }

    /// A directory, and every ancestor of it that is not listed yet.
    pub fn dir(mut self, path: &str) -> FakeTree {
        let mut at = PathBuf::new();
        for component in Path::new(path).components() {
            at.push(component);
            self.kinds_mut().entry(at.clone()).or_insert(TreeKind::Dir);
        }
        self
    }

    /// A regular file with `text`, its parents made directories.
    pub fn file(mut self, path: &str, text: &str) -> FakeTree {
        let parent = Path::new(path).parent().expect("a file has a parent");
        self = self.dir(&parent.display().to_string());
        self.kinds_mut().insert(PathBuf::from(path), TreeKind::File);
        self.files
            .insert(PathBuf::from(path), text.as_bytes().to_vec());
        self
    }

    /// A link, its parents made directories.
    pub fn link(mut self, path: &str) -> FakeTree {
        let parent = Path::new(path).parent().expect("a link has a parent");
        self = self.dir(&parent.display().to_string());
        self.kinds_mut().insert(PathBuf::from(path), TreeKind::Link);
        self
    }
}

impl HostTree for FakeTree {
    fn kind(&self, path: &Path) -> Result<Option<TreeKind>, TreeError> {
        Ok(self.kinds.lock().expect("kinds").get(path).copied())
    }
    fn entries(&self, dir: &Path) -> Result<Vec<(OsString, TreeKind)>, TreeError> {
        Ok(self
            .kinds
            .lock()
            .expect("kinds")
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
        let Some(on_create) = self.writable else {
            panic!("the planner wrote {}/{:?}", parent.display(), name);
        };
        let leaf = parent.join(name);
        let mut kinds = self.kinds.lock().expect("kinds");
        match on_create {
            OnCreate::Fail => {
                return Err(TreeError {
                    path: leaf.display().to_string(),
                    error: "permission denied".to_string(),
                })
            }
            OnCreate::PlantLink => {
                kinds.insert(leaf.clone(), TreeKind::Link);
            }
            OnCreate::Make => {
                kinds.entry(leaf.clone()).or_insert(TreeKind::Dir);
            }
        }
        self.made.lock().expect("made").push(leaf);
        Ok(())
    }
    fn ensure_marker(&self, parent: &Path, _id: &str) -> Result<(), TreeError> {
        panic!("the planner wrote a marker in {}", parent.display())
    }
}
