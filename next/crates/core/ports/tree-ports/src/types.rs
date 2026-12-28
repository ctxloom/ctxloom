//! What is asked of the port and what it answers.

use std::path::{Path, PathBuf};

/// The start of every worker branch.
pub const BRANCH_PREFIX: &str = "ctxloom/";

/// Where a worker's tree is made from and kept. `trees_dir` must be under the
/// data directory and outside every repository; the worker's folder is
/// `trees_dir/<worker>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerSite {
    pub worker: String,
    /// The folder the orchestrator works in, in a repository or not (it may
    /// itself be a worktree, or a subfolder of one).
    pub orchestrator_dir: PathBuf,
    pub trees_dir: PathBuf,
}

impl WorkerSite {
    /// The folder of the worker's tree.
    pub fn folder(&self) -> PathBuf {
        self.trees_dir.join(&self.worker)
    }

    /// The worker's branch.
    pub fn branch(&self) -> String {
        branch_for(&self.worker)
    }
}

/// The branch of a worker: `ctxloom/<worker>` `[inferred]`.
pub fn branch_for(worker: &str) -> String {
    format!("{BRANCH_PREFIX}{worker}")
}

/// Whether `worker` can name a folder and a branch: letters, digits, `-` and
/// `_`, not starting with `-`. (A harp name, adjective-noun, always can.)
pub fn valid_worker(worker: &str) -> bool {
    !worker.is_empty()
        && !worker.starts_with('-')
        && worker
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// What the worker's role says about its folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// A tree of its own, unless the project has no version control.
    OwnTree,
    /// The role says "same folder".
    SameFolder,
}

/// A tree that was made (or that the worker already had).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerTree {
    /// The root of the tree, `trees_dir/<worker>`.
    pub folder: PathBuf,
    /// Where the child starts: the tree's own folder that matches the
    /// folder the orchestrator is in, a subfolder when the orchestrator is in
    /// one (the same as `folder` at the repository's root).
    pub work_dir: PathBuf,
    pub branch: String,
    /// The commit the branch started at, the one the orchestrator was on.
    pub base: String,
    /// The paths in the orchestrator's folder that are changed or new and not
    /// committed, so not in the tree. Asked again at every answer: on a
    /// repeat it says what is uncommitted now.
    pub left_out: Vec<String>,
}

/// Why there is no tree: the child works in its orchestrator's folder, and
/// its agent is told so, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoTree {
    /// The orchestrator's folder is not in a work tree of a repository.
    NoVersionControl,
    /// The role says "same folder".
    RoleSaysSameFolder,
    /// The repository has no commit yet, so there is nothing to branch from.
    NoCommitYet,
    /// git is not installed or cannot be run, so version control cannot be
    /// told `[inferred]`.
    GitUnavailable,
}

/// The answer to a request for a tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TreeAnswer {
    Tree(WorkerTree),
    NoTree(NoTree),
}

/// The build folders that hold what ignored files are not kept for `[inferred]`.
pub const BUILD_FOLDERS: [&str; 6] = [
    "target",
    "node_modules",
    "dist",
    "build",
    ".venv",
    "__pycache__",
];

/// How much of what version control ignores, outside the build folders, is kept for `[inferred]`: 1 MiB for one file.
pub const IGNORED_BYTES: u64 = 1024 * 1024;

/// What a close does with the files that version control ignores. An ignored file that is small and outside the build folders (a
/// key, a local setting) is not thrown away unseen: it keeps the folder. A file in a build folder, and an ignored file larger
/// than `max_bytes`, go with the folder (each file is judged by itself).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IgnoredRule {
    /// A path with a part of one of these names is build output.
    pub build_folders: Vec<String>,
    /// An ignored file outside them is kept while it is no more than this.
    pub max_bytes: u64,
    /// The settings that say the two could not be read, so the two above are ctxloom's own choice and not hers: whatever is ignored
    /// keeps the folder then, build output too `[inferred]`.
    pub settings_unreadable: bool,
}

impl Default for IgnoredRule {
    fn default() -> Self {
        IgnoredRule {
            build_folders: BUILD_FOLDERS.iter().map(|f| (*f).to_owned()).collect(),
            max_bytes: IGNORED_BYTES,
            settings_unreadable: false,
        }
    }
}

/// Why a folder was kept at a close.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeptBecause {
    /// Everything is saved, but small files that version control ignores are in the folder, outside the build folders: their paths in
    /// the tree, which the answer names.
    SmallIgnored { files: Vec<String> },
    /// Changed, staged or new files, nested repositories included.
    Unsaved { files: Vec<String> },
    /// The tree is on a detached HEAD whose commits no branch or tag holds.
    DetachedCommits { head: String },
    /// git itself would not remove it (a submodule, a lock, something it
    /// does not understand): what is there is kept, never forced.
    GitRefused { why: String },
}

/// What a close did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Closed {
    /// The folder is gone; the branch has the commits.
    Removed { folder: PathBuf, branch: String },
    /// The folder was not there (deleted by hand, or closed before); the
    /// branch stays.
    AlreadyGone { folder: PathBuf, branch: String },
    /// The folder stays, with the reason; the branch stays.
    Kept {
        folder: PathBuf,
        branch: String,
        because: KeptBecause,
    },
}

impl Closed {
    /// The folder of the tree, whatever the outcome.
    pub fn folder(&self) -> &Path {
        match self {
            Closed::Removed { folder, .. }
            | Closed::AlreadyGone { folder, .. }
            | Closed::Kept { folder, .. } => folder,
        }
    }
}
