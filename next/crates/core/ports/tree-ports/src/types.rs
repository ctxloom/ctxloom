//! What is asked of the port and what it answers.

use std::path::{Path, PathBuf};

/// The start of every seat branch.
pub const BRANCH_PREFIX: &str = "ctxloom/";

/// Where a seat's tree is made from and kept. `trees_dir` must be under the
/// data directory and outside every repository; the seat's folder is
/// `trees_dir/<seat>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatSite {
    pub seat: String,
    /// The folder the orchestrator works in, in a repository or not (it may
    /// itself be a worktree, or a subfolder of one).
    pub orchestrator_dir: PathBuf,
    pub trees_dir: PathBuf,
}

impl SeatSite {
    /// The folder of the seat's tree.
    pub fn folder(&self) -> PathBuf {
        self.trees_dir.join(&self.seat)
    }

    /// The seat's branch.
    pub fn branch(&self) -> String {
        branch_for(&self.seat)
    }
}

/// The branch of a seat: `ctxloom/<seat>` `[inferred]`.
pub fn branch_for(seat: &str) -> String {
    format!("{BRANCH_PREFIX}{seat}")
}

/// Whether `seat` can name a folder and a branch: letters, digits, `-` and
/// `_`, not starting with `-`. (A harp name, adjective-noun, always can.)
pub fn valid_seat(seat: &str) -> bool {
    !seat.is_empty()
        && !seat.starts_with('-')
        && seat
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// What the seat's role says about its folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// A tree of its own, unless the project has no version control.
    OwnTree,
    /// The role says "same folder".
    SameFolder,
}

/// A tree that was made (or that the seat already had).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatTree {
    /// The root of the tree, `trees_dir/<seat>`.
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
    Tree(SeatTree),
    NoTree(NoTree),
}

/// Why a folder was kept at a close.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeptBecause {
    /// Changed, staged or new files (ignored ones such as build output do not
    /// count `[inferred]`), nested repositories included.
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
