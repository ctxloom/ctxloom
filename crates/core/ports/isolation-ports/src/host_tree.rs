//! The host tree the planner reads and the launcher's ensure step writes one
//! level of. Every read is lstat-wise: it names a link and never follows one,
//! so a path the planner turns into a mount source is vouched for component by
//! component and never `canonicalize`d and trusted.
//!
//! [`walk`] is the one reader of a path under a mount's source. A link on the
//! path, or a non-directory where a directory is needed, is refused with
//! `isolation-ports-protected-path-symlink`. A link on no such path is never
//! looked at: there is no tree walk.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Component, Path, PathBuf};

use coded_diagnostic::{code, Arg, Diagnostic};

/// What an lstat found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeKind {
    Dir,
    File,
    Link,
    Other,
}

/// An I/O failure reading or writing the host tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeError {
    pub path: String,
    pub error: String,
}

/// The host tree, lstat-wise. The implementation is over `Fs`.
pub trait HostTree: Send + Sync {
    /// What `path` is, by lstat; `None` is absent.
    fn kind(&self, path: &Path) -> Result<Option<TreeKind>, TreeError>;
    /// One directory's entries, no recursion, links named.
    fn entries(&self, dir: &Path) -> Result<Vec<(OsString, TreeKind)>, TreeError>;
    /// A regular file's bytes (a gitfile, `commondir`, the marker).
    fn read_small_file(&self, file: &Path) -> Result<Vec<u8>, TreeError>;
    /// Make `parent/name` one level deep: lstat, create, lstat. Never a parent.
    fn ensure_dir(&self, parent: &Path, name: &OsStr) -> Result<(), TreeError>;
    /// Write `parent/project-id` atomically, then lstat and read back.
    fn ensure_marker(&self, parent: &Path, id: &str) -> Result<(), TreeError>;
}

/// Where a walk ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Walked {
    /// The path exists, and this is its kind (never a link).
    Found(PathBuf, TreeKind),
    /// The first component that does not exist.
    Absent(PathBuf),
}

/// Why a walk was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WalkRefusal {
    /// A link, or a non-directory where a directory is needed, at `path`
    /// (the walked component `component`). A component that is not a plain
    /// name cannot be vouched for and is refused the same way.
    ProtectedPathSymlink { path: String, component: String },
    /// The tree could not be read.
    Unreadable { path: String, error: String },
}

/// Reach `base/rel` one component at a time from `base`, the owning mount's
/// canonical source. Every component but the last must be a real directory;
/// the last must not be a link.
pub fn walk(tree: &dyn HostTree, base: &Path, rel: &Path) -> Result<Walked, WalkRefusal> {
    if let Some(odd) = rel
        .components()
        .find(|c| !matches!(c, Component::Normal(_)))
    {
        return Err(refuse_link(base, odd.as_os_str()));
    }
    let mut at = base.to_path_buf();
    let mut components = rel.components().peekable();
    while let Some(component) = components.next() {
        let Component::Normal(name) = component else {
            unreachable!("rel was checked to hold plain names only");
        };
        at.push(name);
        let kind = tree.kind(&at).map_err(unreadable)?;
        match kind {
            None => return Ok(Walked::Absent(at)),
            Some(TreeKind::Link) => return Err(refuse_link(&at, name)),
            Some(kind) if components.peek().is_some() && kind != TreeKind::Dir => {
                return Err(refuse_link(&at, name));
            }
            Some(kind) if components.peek().is_none() => return Ok(Walked::Found(at, kind)),
            Some(_) => {}
        }
    }
    Ok(Walked::Found(at, TreeKind::Dir))
}

fn refuse_link(path: &Path, component: &OsStr) -> WalkRefusal {
    WalkRefusal::ProtectedPathSymlink {
        path: path.display().to_string(),
        component: component.to_string_lossy().into_owned(),
    }
}

fn unreadable(e: TreeError) -> WalkRefusal {
    WalkRefusal::Unreadable {
        path: e.path,
        error: e.error,
    }
}

impl fmt::Display for WalkRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for WalkRefusal {}

impl Diagnostic for WalkRefusal {
    fn code(&self) -> &str {
        match self {
            WalkRefusal::ProtectedPathSymlink { .. } => code!("protected-path-symlink"),
            WalkRefusal::Unreadable { .. } => code!("host-tree-unreadable"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            WalkRefusal::ProtectedPathSymlink { path, component } => vec![
                ("path", path.as_str().into()),
                ("component", component.as_str().into()),
            ],
            WalkRefusal::Unreadable { path, error } => {
                vec![
                    ("path", path.as_str().into()),
                    ("error", error.as_str().into()),
                ]
            }
        }
    }
}

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(WalkRefusal::ProtectedPathSymlink {
            path: "/p/.ctxloom".to_string(),
            component: ".ctxloom".to_string(),
        }),
        Box::new(WalkRefusal::Unreadable {
            path: "/p".to_string(),
            error: "permission denied".to_string(),
        }),
    ]
}

#[cfg(test)]
#[path = "host_tree.test.rs"]
mod tests;
