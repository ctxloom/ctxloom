//! The git layer, and the gitfile resolver the hooks entry shares.
//!
//! For a mount source S the resolver reads `S/.git` through the host tree,
//! which never follows a link: a directory is the git directory and its own
//! common directory; a FILE is a gitfile (`gitdir: <path>`, relative to S)
//! whose target's `commondir` names the common directory (a linked worktree,
//! a submodule checked out as a project, `--separate-git-dir`).

use std::path::{Component, Path, PathBuf};

use crate::{
    walk, Access, HostTree, ImplicitMount, LayerAt, LayerMount, LayerName, LayerRefusal,
    MountLayer, TreeKind, Walked,
};

const NAME: LayerName = LayerName::new("git");

/// The git directories of one source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitDirs {
    /// The common git directory: the one `hooks` lives in.
    pub common: PathBuf,
    /// Whether `.git` was a file, so the common directory may lie outside the
    /// source.
    pub from_gitfile: bool,
}

/// `source`'s git directories; `None` when it has no `.git`.
pub fn git_dirs(tree: &dyn HostTree, source: &Path) -> Result<Option<GitDirs>, LayerRefusal> {
    let dot_git = match walk(tree, source, Path::new(".git"))? {
        Walked::Absent(_) => return Ok(None),
        Walked::Found(path, kind) => (path, kind),
    };
    let unresolved = |path: &Path| LayerRefusal::GitDirUnresolved {
        project: source.display().to_string(),
        path: path.display().to_string(),
    };
    match dot_git {
        (path, TreeKind::Dir) => Ok(Some(GitDirs {
            common: path,
            from_gitfile: false,
        })),
        (path, TreeKind::File) => {
            let text = tree.read_small_file(&path).map_err(|_| unresolved(&path))?;
            let named = gitdir_of(&text).ok_or_else(|| unresolved(&path))?;
            let gitdir = lexical(&source.join(named));
            require_dir(tree, &gitdir, &unresolved)?;
            let common = match common_dir_of(tree, &gitdir)? {
                Some(rel) => lexical(&gitdir.join(rel)),
                None => gitdir,
            };
            require_dir(tree, &common, &unresolved)?;
            Ok(Some(GitDirs {
                common,
                from_gitfile: true,
            }))
        }
        (path, _) => Err(unresolved(&path)),
    }
}

/// The `gitdir:` line of a gitfile.
fn gitdir_of(text: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(text).ok()?;
    let line = text.lines().next()?;
    let path = line.strip_prefix("gitdir:")?.trim();
    (!path.is_empty()).then(|| path.to_string())
}

/// The `commondir` file of a git directory, trimmed; `None` when absent.
fn common_dir_of(tree: &dyn HostTree, gitdir: &Path) -> Result<Option<String>, LayerRefusal> {
    match walk(tree, gitdir, Path::new("commondir"))? {
        Walked::Absent(_) => Ok(None),
        Walked::Found(path, TreeKind::File) => {
            let bytes = tree
                .read_small_file(&path)
                .map_err(|_| unresolved_at(gitdir, &path))?;
            let text = String::from_utf8_lossy(&bytes).trim().to_string();
            Ok((!text.is_empty()).then_some(text))
        }
        Walked::Found(path, _) => Err(unresolved_at(gitdir, &path)),
    }
}

fn unresolved_at(project: &Path, path: &Path) -> LayerRefusal {
    LayerRefusal::GitDirUnresolved {
        project: project.display().to_string(),
        path: path.display().to_string(),
    }
}

/// `path` is a real directory, reached from the root one component at a time:
/// a link anywhere on it is refused, an absent or non-directory end is
/// `unresolved`.
fn require_dir(
    tree: &dyn HostTree,
    path: &Path,
    unresolved: &dyn Fn(&Path) -> LayerRefusal,
) -> Result<(), LayerRefusal> {
    let rel = path.strip_prefix("/").map_err(|_| unresolved(path))?;
    match walk(tree, Path::new("/"), rel)? {
        Walked::Found(_, TreeKind::Dir) => Ok(()),
        _ => Err(unresolved(path)),
    }
}

/// `.` and `..` removed lexically. A link that would change the meaning of a
/// `..` is caught afterwards: the result is walked component by component and
/// a link there is refused.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// What a tool inside a container needs of a git repository: its common git
/// directory, writable, when the project's `.git` is a file.
pub struct GitLayer;

impl MountLayer for GitLayer {
    fn name(&self) -> LayerName {
        NAME
    }

    fn mounts(&self, at: &LayerAt, tree: &dyn HostTree) -> Result<Vec<LayerMount>, LayerRefusal> {
        let mut declared: Vec<LayerMount> = Vec::new();
        for source in at.implicit {
            let Some(dirs) = git_dirs(tree, Path::new(&source.host))? else {
                continue;
            };
            if !dirs.from_gitfile || gives_rw(at.implicit, &dirs.common) {
                continue;
            }
            let host = dirs.common.display().to_string();
            if declared.iter().any(|d| d.host() == host) {
                continue;
            }
            declared.push(LayerMount::declared(
                NAME,
                host,
                Access::Rw,
                format!("git: the common git directory of {}", source.host),
            ));
        }
        Ok(declared)
    }
}

/// Whether an implicit mount already gives `dir` with rw access.
fn gives_rw(implicit: &[ImplicitMount], dir: &Path) -> bool {
    implicit
        .iter()
        .any(|m| m.access == Access::Rw && dir.starts_with(&m.host))
}

#[cfg(test)]
#[path = "git.test.rs"]
mod tests;
