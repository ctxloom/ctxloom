//! The port that gives a child worker a git worktree of its own, and takes it
//! back when the child is closed.
//!
//! A tree is made for a worker from the folder its orchestrator works in, under a
//! folder of ctxloom's data directory that lies outside every repository. The
//! answer is either a tree (folder, branch, base commit, and the files left
//! out because they were not committed) or "no tree" with the reason, in which
//! case the child works in its orchestrator's folder. At a close the folder
//! goes only if nothing in it is unsaved; the branch is never removed.
//!
//! The port is named after what the worker needs, not after git: an adapter says
//! what it kept and why in the terms below.

mod error;
mod types;

pub use error::{diagnostic_samples, TreeError, EN_US};
pub use types::{
    branch_for, valid_worker, Closed, IgnoredRule, KeptBecause, NoTree, Placement, TreeAnswer,
    WorkerSite, WorkerTree, BRANCH_PREFIX, BUILD_FOLDERS, IGNORED_BYTES,
};

/// Makes and takes back the worktrees of workers.
pub trait WorkerTrees {
    /// A tree for `site`'s worker, or why there is none.
    ///
    /// Making it again for the same worker answers the same tree (the folder,
    /// branch and base commit it has), also after a crash between the making
    /// and the answer, after a close that kept the branch, and after somebody
    /// deleted the folder by hand. Never forced: a folder that is not the
    /// worker's own tree is refused ([`TreeError::Occupied`]).
    fn make(&self, site: &WorkerSite, placement: Placement) -> Result<TreeAnswer, TreeError>;

    /// As [`WorkerTrees::make`], from the commit `commit` when one is named (it must be a commit of the repository), and else from the
    /// one that the directory of the site is on. An implementation that cannot start elsewhere answers as `make` does.
    fn make_at(
        &self,
        site: &WorkerSite,
        placement: Placement,
        _commit: Option<&str>,
    ) -> Result<TreeAnswer, TreeError> {
        self.make(site, placement)
    }

    /// Takes the tree of `site`'s worker back: the folder is removed only when
    /// nothing in it is unsaved, the branch never. What is kept is said,
    /// with the reason; a kept folder is not an error.
    fn close(&self, site: &WorkerSite) -> Result<Closed, TreeError>;

    /// As [`WorkerTrees::close`], with the rule for the files that version control ignores. An implementation that has no such files
    /// to tell of leaves it to `close`.
    fn close_with(&self, site: &WorkerSite, _ignored: &IgnoredRule) -> Result<Closed, TreeError> {
        self.close(site)
    }
}
