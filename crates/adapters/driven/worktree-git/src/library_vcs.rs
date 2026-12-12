//! The `LibraryVcs` port over the git command line (D-vcs): the library's
//! history in a git repository ctxloom owns: one ctxloom made, marked in its own
//! git config, whose root is the tree's own directory. A repository a human
//! made, at the tree's root or around it (a project's `.ctxloom`), is left
//! alone: ctxloom adds no commit to their branch (D-cli-commit).
//!
//! A change is recorded as ONE commit that adds only the paths of its step
//! (`git add` and `git commit --only` of those pathspecs, taken literally),
//! with the request and the run as trailers, inside the tree's lock so two
//! steps never run git's index at once; no hook runs and nothing is signed for
//! it (`--no-verify`, `core.hooksPath` at the null device, `commit.gpgsign=false`): a
//! signing prompt or a slow hook would stall a daemon write. That is a policy
//! for repositories ctxloom owns, which carry its mark (see
//! [`GitLibraryVcs::own`]); a repository a human made is never committed to.
//! Content ids are ctxloom's (the SHA-256 of the bytes), never git's object
//! ids, so what is listed here is comparable with what the aggregate folded.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ctxloom_ports::{
    Base, Checkout, Commit, Failure, Integrated, LibraryVcs, Revision, Step, LIBRARY_PATHS,
    LOCK_DIR,
};
use file_system::Fs;
use sha2::{Digest, Sha256};

use crate::error::WorktreeError;
use crate::git::{Git, GitError};

/// The tree's own lock, a file of its own below [`LOCK_DIR`] (the per-path
/// locks there are named by an id of their path, which cannot be this).
const TREE_LOCK: &str = "tree.lock";

/// The git config key that marks a repository as ctxloom's own.
const OWNED_KEY: &str = "ctxloom.owned";

/// Who a commit is made as when git knows none.
const FALLBACK_NAME: &str = "ctxloom";
const FALLBACK_EMAIL: &str = "ctxloom@localhost";

/// The library's version control over git.
#[derive(Clone, Debug)]
pub struct GitLibraryVcs {
    fs: Arc<dyn Fs>,
    git: Git,
    lock_wait: Duration,
}

impl GitLibraryVcs {
    /// The library's version control over `git`, its tree locks on `fs`.
    pub fn new(fs: Arc<dyn Fs>, git: Git) -> GitLibraryVcs {
        GitLibraryVcs {
            fs,
            git,
            lock_wait: file_lock::LOCK_WAIT,
        }
    }

    /// This, waiting `wait` for a tree's lock instead of the usual time.
    #[must_use]
    pub fn lock_waiting(self, wait: Duration) -> GitLibraryVcs {
        GitLibraryVcs {
            lock_wait: wait,
            ..self
        }
    }

    /// Whether ctxloom owns the repository at `tree`: it made it (its own git
    /// config says `ctxloom.owned`, set by [`GitLibraryVcs::own`] when ctxloom
    /// itself inits the repository) and the tree is its root. A repository a
    /// human made, even at the tree's root, is theirs. A tree with no `.git`
    /// is decided without running git.
    fn owned(&self, tree: &Path) -> bool {
        if self.fs.symlink_metadata(&tree.join(".git")).is_err() {
            return false;
        }
        let marked = self
            .git
            .run(
                tree,
                &["config", "--local", "--type=bool", "--get", OWNED_KEY],
            )
            .is_ok_and(|value| value.trim() == "true");
        if !marked {
            return false;
        }
        let Ok(top) = self.git.run(tree, &["rev-parse", "--show-toplevel"]) else {
            return false;
        };
        let (Ok(top), Ok(tree)) = (
            self.fs.canonicalize(Path::new(top.trim())),
            self.fs.canonicalize(tree),
        ) else {
            return false;
        };
        top == tree
    }

    /// The repository at `tree` marked as ctxloom's own: one key in its own
    /// git config (`ctxloom.owned`), written by whoever inits the library's
    /// repository and by no one else, so ctxloom never commits into one a
    /// human made.
    pub fn own(&self, tree: &str) -> Result<(), Failure> {
        self.run(
            "own",
            Path::new(tree),
            &["config", "--local", OWNED_KEY, "true"],
        )
        .map(drop)
    }

    /// `git args` in `tree`, git's words as the operation's failure.
    fn run(&self, operation: &str, tree: &Path, args: &[&str]) -> Result<String, Failure> {
        self.git.run(tree, args).map_err(|e| failed(operation, &e))
    }

    fn run_bytes(&self, operation: &str, tree: &Path, args: &[&str]) -> Result<Vec<u8>, Failure> {
        self.git
            .run_bytes(tree, args)
            .map_err(|e| failed(operation, &e))
    }

    /// The tree's lock, taken and held until the guard drops.
    fn locked(&self, tree: &Path) -> Result<file_lock::Locked, Failure> {
        let path = tree.join(LOCK_DIR).join(TREE_LOCK);
        if let Some(dir) = path.parent() {
            self.fs
                .create_dir_all(dir, os::Mode::from_bits(0o755))
                .map_err(|e| locked_failure(tree, &e.to_string()))?;
        }
        file_lock::lock_within(&*self.fs, &path, self.lock_wait)
            .map_err(|e| locked_failure(tree, &e.to_string()))
    }

    /// The revision `HEAD` names, none before the first commit.
    fn head(&self, tree: &Path) -> Option<Revision> {
        self.git
            .run(tree, &["rev-parse", "--verify", "-q", "HEAD"])
            .ok()
            .map(|id| Revision::new(id.trim()))
    }

    /// The library's files at `rev` (`HEAD` when none), by path, with the
    /// object each is stored as.
    fn files_at(&self, tree: &Path, rev: &str) -> Result<Vec<(String, String)>, Failure> {
        let mut args = vec!["ls-tree", "-r", "-z", rev, "--"];
        args.extend(LIBRARY_PATHS);
        let listed = match self.run_bytes("list", tree, &args) {
            Ok(listed) => listed,
            // A repository with no revision yet lists nothing.
            Err(_) if rev == "HEAD" && self.head(tree).is_none() => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut files: Vec<(String, String)> = listed
            .split(|byte| *byte == 0)
            .filter(|entry| !entry.is_empty())
            .filter_map(|entry| {
                let text = String::from_utf8_lossy(entry);
                let (meta, path) = text.split_once('\t')?;
                let object = meta.split_whitespace().nth(2)?;
                Some((path.to_string(), object.to_string()))
            })
            .collect();
        files.sort();
        Ok(files)
    }

    /// The content id of the blob `object`.
    fn content_id(&self, tree: &Path, object: &str) -> Result<String, Failure> {
        let bytes = self.run_bytes("list", tree, &["cat-file", "blob", object])?;
        Ok(hex::encode(Sha256::digest(bytes)))
    }

    /// The `core.hooksPath` of a commit: the host's null device, a directory
    /// that holds no hook and that no one can write one into, so no hook of any
    /// kind (the repository's, `post-commit`, or a global one) runs inside a
    /// daemon's write.
    fn no_hooks() -> &'static str {
        match os::host().flavor() {
            os::Flavor::Unix => "/dev/null",
            _ => "NUL",
        }
    }

    fn commit_in(
        &self,
        dir: &Path,
        change: &Commit,
        left: &[Base],
    ) -> Result<Option<Revision>, Failure> {
        if !self.owned(dir) || change.paths.is_empty() {
            return Ok(None);
        }
        let _locked = self.locked(dir)?;
        self.holds(dir, left)?;
        let specs: Vec<String> = change.paths.iter().map(|path| literal(path)).collect();
        let mut status = vec!["status", "--porcelain", "--untracked-files=all", "--"];
        status.extend(specs.iter().map(String::as_str));
        if self.run("commit", dir, &status)?.trim().is_empty() {
            return Ok(None);
        }
        let mut add = vec!["add", "-A", "--"];
        add.extend(specs.iter().map(String::as_str));
        self.run("commit", dir, &add)?;
        let mut message = format!(
            "{}\n\nCtxloom-Request: {}",
            change.subject, change.request_id
        );
        if let Some(run) = &change.run {
            message.push_str(&format!("\nCtxloom-Run: {run}"));
        }
        let identity = self.identity(dir);
        let hooks = format!("core.hooksPath={}", GitLibraryVcs::no_hooks());
        let mut commit: Vec<&str> = identity.iter().map(String::as_str).collect();
        commit.extend([
            "-c",
            hooks.as_str(),
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "--no-verify",
            "--only",
            "-m",
            message.as_str(),
            "--",
        ]);
        commit.extend(specs.iter().map(String::as_str));
        self.run("commit", dir, &commit)?;
        let head = self.head(dir);
        self.recorded(dir, left)?;
        Ok(head)
    }

    /// Every path of `left` still holds the content id the step wrote: the
    /// file's own, or none where the step took it away.
    fn holds(&self, tree: &Path, left: &[Base]) -> Result<(), Failure> {
        for wrote in left {
            if self.file_id(tree, &wrote.path) != wrote.oid {
                return Err(changed(&wrote.path));
            }
        }
        Ok(())
    }

    /// The revision just made holds, at every path of `left`, what the step
    /// wrote: a file replaced between the check and the commit is found here.
    fn recorded(&self, tree: &Path, left: &[Base]) -> Result<(), Failure> {
        for wrote in left {
            let spec = format!("HEAD:{}", wrote.path);
            let held = match self.git.run_bytes(tree, &["cat-file", "blob", &spec]) {
                Ok(bytes) => hex::encode(Sha256::digest(bytes)),
                Err(_) => String::new(),
            };
            if held != wrote.oid {
                return Err(changed(&wrote.path));
            }
        }
        Ok(())
    }

    /// The content id of the file `path` of `tree` as it is now; empty where
    /// there is no file.
    fn file_id(&self, tree: &Path, path: &str) -> String {
        let at = tree.join(path);
        match self.fs.metadata(&at) {
            Ok(meta) if meta.kind == file_system::Kind::File => self
                .fs
                .read(&at)
                .map(|bytes| hex::encode(Sha256::digest(bytes)))
                .unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// The identity a commit is made as: git's own, else ctxloom's.
    fn identity(&self, tree: &Path) -> Vec<String> {
        let user = self.git.user(tree);
        let name = if user.name.is_empty() {
            FALLBACK_NAME.to_string()
        } else {
            user.name
        };
        let email = if user.email.is_empty() {
            FALLBACK_EMAIL.to_string()
        } else {
            user.email
        };
        vec![
            "-c".to_string(),
            format!("user.name={name}"),
            "-c".to_string(),
            format!("user.email={email}"),
        ]
    }
}

fn failed(operation: &str, why: &GitError) -> Failure {
    match why.diagnostic() {
        Some(timed_out) => Box::new(timed_out),
        None => Box::new(WorktreeError::LibraryVcs {
            operation: operation.to_string(),
            why: why.to_string(),
        }),
    }
}

fn changed(path: &str) -> Failure {
    Box::new(WorktreeError::StepChanged {
        path: path.to_string(),
    })
}

fn locked_failure(tree: &Path, why: &str) -> Failure {
    Box::new(WorktreeError::TreeLocked {
        tree: tree.display().to_string(),
        why: why.to_string(),
    })
}

/// A pathspec that names `path` exactly, whatever it holds of git's globs.
fn literal(path: &str) -> String {
    format!(":(literal){path}")
}

impl LibraryVcs for GitLibraryVcs {
    fn open(&self, tree: &str, base: Option<&Revision>) -> Result<Option<Checkout>, Failure> {
        let dir = Path::new(tree);
        if !self.owned(dir) {
            return Ok(None);
        }
        if let Some(base) = base {
            self.run("open", dir, &["merge", "--ff-only", base.as_str()])?;
        }
        Ok(Some(Checkout {
            dir: tree.to_string(),
            head: self.head(dir),
        }))
    }

    fn list(&self, tree: &str, at: Option<&Revision>) -> Result<Vec<Base>, Failure> {
        let dir = Path::new(tree);
        if !self.owned(dir) {
            return Ok(Vec::new());
        }
        let rev = at.map_or("HEAD", Revision::as_str);
        self.files_at(dir, rev)?
            .into_iter()
            .map(|(path, object)| {
                Ok(Base {
                    oid: self.content_id(dir, &object)?,
                    path,
                })
            })
            .collect()
    }

    fn commit(&self, tree: &str, change: &Commit) -> Result<Option<Revision>, Failure> {
        self.commit_in(Path::new(tree), change, &[])
    }

    fn record(&self, tree: &str, step: &Step) -> Result<Option<Revision>, Failure> {
        let revision = self.commit_in(Path::new(tree), &step.change, &step.left)?;
        if let Some(destination) = &step.destination {
            self.commit_in(
                Path::new(&destination.tree),
                &destination.change,
                &destination.left,
            )?;
        }
        Ok(revision)
    }

    fn integrate(&self, tree: &str, revision: &Revision) -> Result<Integrated, Failure> {
        let dir = Path::new(tree);
        if !self.owned(dir) {
            return Ok(Integrated::Unreachable);
        }
        // The primary checkout is the first one git lists: its branch is the
        // canonical one.
        let listed = self.run("integrate", dir, &["worktree", "list", "--porcelain"])?;
        let Some(primary) = listed
            .lines()
            .find_map(|line| line.strip_prefix("worktree "))
            .map(PathBuf::from)
        else {
            return Ok(Integrated::Unreachable);
        };
        let canonical = match self.git.run(&primary, &["rev-parse", "--verify", "HEAD"]) {
            Ok(head) => head.trim().to_string(),
            Err(_) => return Ok(Integrated::Unreachable),
        };
        let rev = revision.as_str();
        if self
            .git
            .run(&primary, &["merge-base", "--is-ancestor", &canonical, rev])
            .is_err()
        {
            let base = self.run("integrate", dir, &["merge-base", &canonical, rev])?;
            let base = base.trim();
            let changed = |from: &str, to: &str| -> Result<Vec<String>, Failure> {
                let names = self.run("integrate", dir, &["diff", "--name-only", "-z", from, to])?;
                Ok(names
                    .split('\0')
                    .filter(|name| !name.is_empty())
                    .map(str::to_string)
                    .collect())
            };
            let ours = changed(base, &canonical)?;
            let mut both: Vec<String> = changed(base, rev)?
                .into_iter()
                .filter(|path| ours.contains(path))
                .collect();
            both.sort();
            return Ok(Integrated::Conflict(both));
        }
        self.run(
            "integrate",
            &primary,
            &["merge", "--ff-only", "--quiet", rev],
        )?;
        Ok(self
            .head(&primary)
            .map_or(Integrated::Unreachable, Integrated::Integrated))
    }

    fn advance(&self, tree: &str, to: &Revision) -> Result<Revision, Failure> {
        let dir = Path::new(tree);
        self.run(
            "advance",
            dir,
            &["merge", "--ff-only", "--quiet", to.as_str()],
        )?;
        self.head(dir)
            .ok_or_else(|| failed("advance", &GitError::Said("no revision".to_string())))
    }

    fn diff(&self, tree: &str, from: &Revision, to: &Revision) -> Result<Vec<Base>, Failure> {
        let dir = Path::new(tree);
        let held = |rev: &Revision| -> Result<std::collections::BTreeMap<String, String>, Failure> {
            self.files_at(dir, rev.as_str())?
                .into_iter()
                .map(|(path, object)| Ok((path, self.content_id(dir, &object)?)))
                .collect()
        };
        let (was, now) = (held(from)?, held(to)?);
        let mut changed = Vec::new();
        for path in was
            .keys()
            .chain(now.keys())
            .collect::<std::collections::BTreeSet<_>>()
        {
            let (before, after) = (was.get(path), now.get(path));
            if before != after {
                changed.push(Base {
                    path: path.clone(),
                    oid: after.cloned().unwrap_or_default(),
                });
            }
        }
        Ok(changed)
    }

    fn show(
        &self,
        tree: &str,
        revision: &Revision,
        path: &str,
    ) -> Result<Option<Vec<u8>>, Failure> {
        let dir = Path::new(tree);
        let spec = format!("{}:{path}", revision.as_str());
        if self.git.run(dir, &["cat-file", "-e", &spec]).is_err() {
            return Ok(None);
        }
        self.run_bytes("show", dir, &["cat-file", "blob", &spec])
            .map(Some)
    }

    fn release(&self, _tree: &str) -> Result<(), Failure> {
        Ok(())
    }
}

#[cfg(test)]
#[path = "library_vcs.test.rs"]
mod tests;
