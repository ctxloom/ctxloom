//! What the worker's files are, as the host gives them: plain data in and out, no git and no path of a repository in the reactor. The
//! host's is built on `tree-ports` (the worktrees) and the file system (the damaged record, the written text).

use std::sync::Arc;

use worker_v2::domain::Change;

/// A worktree that was made, or found as it was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tree {
    pub directory: String,
    pub branch: String,
    /// What was not committed, and so is not in it.
    pub left_out: Vec<String>,
}

/// Why there is none, and what to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoTree {
    pub why: String,
    pub todo: String,
}

/// How a worktree ended at a close.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    Removed,
    AlreadyGone,
    /// It stays, and what keeps it.
    Kept {
        keeps: String,
    },
    Failed {
        why: String,
    },
}

/// What came of writing the agreed text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Written {
    /// The file has the agreed text: written now, or it had it already.
    Yes,
    /// The file is not the one that was seen (neither the old text nor the new): it is left alone.
    Changed,
    Failed(String),
}

/// The host's work with files. Each call is complete when it returns, and asked again finds what the first did.
pub trait Files: Send + Sync {
    /// A worktree for the worker `worker`, from the project `project` and the commit (empty: the one the project is on).
    fn make_tree(&self, worker: &str, project: &str, commit: &str) -> Result<Tree, NoTree>;
    /// Takes the worktree back: the directory goes only if nothing in it is unsaved; the branch stays.
    fn end_tree(&self, worker: &str, project: &str, directory: &str, branch: &str) -> Ended;
    /// Moves the one file that cannot be read aside, unchanged, with what is beside it, and says where it lies now (also when an earlier
    /// try moved it); or why it could not be moved, which the person reads and can ask again after. `session` is the damaged run's.
    fn set_aside(&self, worker: &str, session: &str, file: &str) -> Result<String, String>;
    /// Writes the agreed text into the file, if the file is still the one that was asked about (`change.old_id` is the id of its text).
    fn write_change(&self, directory: &str, change: &Change) -> Written;
}

/// The host's work with files, held by the reactor: a named type, so that the reactor holds a field and no channel or table.
#[derive(Clone)]
pub struct HostFiles(Arc<dyn Files>);

impl HostFiles {
    pub fn new(files: Arc<dyn Files>) -> HostFiles {
        HostFiles(files)
    }

    pub(crate) fn files(&self) -> Arc<dyn Files> {
        Arc::clone(&self.0)
    }
}

/// The files that refuse everything, each with its own code: what a handler made by angzarr's generated `register()` would have (it is
/// never called by us), and what a test that does no file work gives, so that it is never silent.
pub struct NoFiles;

impl Files for NoFiles {
    fn make_tree(&self, _: &str, _: &str, _: &str) -> Result<Tree, NoTree> {
        Err(NoTree {
            why: "worker-app-without-files".to_owned(),
            todo: "this daemon has no files to work with".to_owned(),
        })
    }

    fn end_tree(&self, _: &str, _: &str, _: &str, _: &str) -> Ended {
        Ended::Failed {
            why: "worker-app-without-files".to_owned(),
        }
    }

    fn set_aside(&self, _: &str, _: &str, _: &str) -> Result<String, String> {
        Err("worker-app-without-files".to_owned())
    }

    fn write_change(&self, _: &str, _: &Change) -> Written {
        Written::Failed("worker-app-without-files".to_owned())
    }
}

impl Default for HostFiles {
    fn default() -> HostFiles {
        HostFiles(Arc::new(NoFiles))
    }
}

impl std::fmt::Debug for HostFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HostFiles")
    }
}
