//! The host's work with the files of the workers: the worktrees through `tree-ports` (git is the adapter's, written nowhere here), the
//! damaged run record moved aside, and the agreed text written into a file if it is still the one that was seen.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::{Fs, Perms};
use sha2::{Digest as _, Sha256};
use tree_ports::{
    Closed, IgnoredRule, KeptBecause, NoTree as NoTreeWhy, Placement, TreeAnswer, WorkerSite,
    WorkerTrees,
};
use worker_app::{Ended, Files, NoTree, Tree, Written};
use worker_v2::domain::Change;

/// The files of the workers on this machine.
pub struct TreeFiles {
    trees: Arc<dyn WorkerTrees + Send + Sync>,
    fs: Arc<dyn Fs>,
    /// Under it each worker's worktree lies, outside every repository.
    trees_dir: PathBuf,
    /// Sets a file of a worker aside (`worker_host::aside::setter`).
    aside: worker_host::aside::SetsAside,
    rule: IgnoredRule,
}

impl TreeFiles {
    pub fn new(
        trees: Arc<dyn WorkerTrees + Send + Sync>,
        fs: Arc<dyn Fs>,
        trees_dir: PathBuf,
        aside: worker_host::aside::SetsAside,
        rule: IgnoredRule,
    ) -> TreeFiles {
        TreeFiles {
            trees,
            fs,
            trees_dir,
            aside,
            rule,
        }
    }

    fn site(&self, worker: &str, project: &str) -> WorkerSite {
        WorkerSite {
            worker: worker.to_owned(),
            orchestrator_dir: PathBuf::from(project),
            trees_dir: self.trees_dir.clone(),
        }
    }
}

fn id_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn why_none(none: &NoTreeWhy) -> (String, String) {
    match none {
        NoTreeWhy::NoVersionControl => (
            "the project has no version control".to_owned(),
            "work in the directory of its orchestrator, or put the project under version control"
                .to_owned(),
        ),
        NoTreeWhy::RoleSaysSameFolder => (
            "its role says the same directory".to_owned(),
            "none: it works in its orchestrator's directory".to_owned(),
        ),
        NoTreeWhy::NoCommitYet => (
            "the project has no commit yet".to_owned(),
            "make a first commit, and ask again".to_owned(),
        ),
        NoTreeWhy::GitUnavailable => (
            "git cannot be run".to_owned(),
            "see that git is installed and on the path, and ask again".to_owned(),
        ),
    }
}

fn keeps(because: &KeptBecause) -> String {
    match because {
        KeptBecause::SmallIgnored { files } => format!(
            "small files that version control ignores: {}",
            files.join(", ")
        ),
        KeptBecause::Unsaved { files } => format!("work that is not saved: {}", files.join(", ")),
        KeptBecause::DetachedCommits { head } => format!("commits that no branch has, at {head}"),
        KeptBecause::GitRefused { why } => format!("git refused: {why}"),
    }
}

impl Files for TreeFiles {
    fn make_tree(&self, worker: &str, project: &str, commit: &str) -> Result<Tree, NoTree> {
        // From the commit that was named, else from the one that `project` is on: the directory of the orchestrator, which for a worker
        // with a worktree of its own is that worktree. Making it again answers the same tree.
        let commit = (!commit.is_empty()).then_some(commit);
        match self
            .trees
            .make_at(&self.site(worker, project), Placement::OwnTree, commit)
        {
            Ok(TreeAnswer::Tree(tree)) => Ok(Tree {
                directory: tree.work_dir.display().to_string(),
                branch: tree.branch,
                left_out: tree.left_out,
            }),
            Ok(TreeAnswer::NoTree(none)) => {
                let (why, todo) = why_none(&none);
                Err(NoTree { why, todo })
            }
            Err(error) => Err(NoTree {
                why: error.to_string(),
                todo: "free the branch or the directory, and ask again".to_owned(),
            }),
        }
    }

    fn end_tree(&self, worker: &str, project: &str, _directory: &str, _branch: &str) -> Ended {
        // The project is where the repository is looked for: a directory that was deleted by hand has its entry cleared, that one only.
        match self
            .trees
            .close_with(&self.site(worker, project), &self.rule)
        {
            Ok(Closed::Removed { .. }) => Ended::Removed,
            Ok(Closed::AlreadyGone { .. }) => Ended::AlreadyGone,
            Ok(Closed::Kept { because, .. }) => Ended::Kept {
                keeps: keeps(&because),
            },
            Err(error) => Ended::Failed {
                why: error.to_string(),
            },
        }
    }

    fn set_aside(&self, _worker: &str, session: &str, file: &str) -> Result<String, String> {
        // The file is the one that the event names: no guess, and nothing else is moved. The lock that is taken for the move is the one
        // that the runner of the session holds: the place of the session, never the worker's own name.
        (self.aside)(crate::held::place_of(session).as_str(), file)
    }

    fn write_change(&self, directory: &str, change: &Change) -> Written {
        let fail = |why: String| Written::Failed(why);
        let file = Path::new(&change.file);
        // The directory of the worker and the parent of the file, each as it is now, links resolved: the parent must lie under the
        // directory. The file itself is never followed.
        let Ok(root) = self.fs.canonicalize(Path::new(directory)) else {
            return fail(format!("the directory {directory} cannot be resolved"));
        };
        let Some(parent) = file.parent() else {
            return fail(format!("{} has no directory", change.file));
        };
        let Ok(parent) = self.fs.canonicalize(parent) else {
            return fail(format!(
                "the directory of {} cannot be resolved",
                change.file
            ));
        };
        if !parent.starts_with(&root) {
            return fail(format!("{} is not under {directory}", change.file));
        }
        let Some(name) = file.file_name() else {
            return fail(format!("{} names no file", change.file));
        };
        let path = parent.join(name);
        let present = match self.fs.symlink_metadata(&path) {
            Ok(meta) if meta.kind == file_system::Kind::Symlink => {
                return fail(format!("{} is a link, which is not replaced", change.file));
            }
            Ok(meta) if meta.kind != file_system::Kind::File => {
                return fail(format!("{} is not a file", change.file));
            }
            Ok(_) => match self.fs.read(&path) {
                Ok(bytes) => bytes,
                Err(e) => return fail(format!("{} cannot be read: {e}", change.file)),
            },
            // Only a file that is not there is empty.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return fail(format!("{} cannot be looked at: {e}", change.file)),
        };
        // The file has the agreed text already: it counts as written. One that has neither the old text nor the new is left alone.
        if present == change.new_text.as_bytes() {
            return Written::Yes;
        }
        if id_of(&present) != change.old_id {
            return Written::Changed;
        }
        // Written beside it and renamed over it: the file is whole or as it was.
        match self.fs.write_atomic(
            &path,
            change.new_text.as_bytes(),
            Perms::KeepOr(os::Mode::from_bits(0o644)),
        ) {
            Ok(()) => Written::Yes,
            Err(error) => fail(error.to_string()),
        }
    }
}
