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
    Base, Checkout, Commit, Failure, Integrated, LibraryVcs, Revision, LIBRARY_PATHS, LOCK_DIR,
};
use file_system::Fs;
use sha2::{Digest, Sha256};

use crate::error::WorktreeError;
use crate::git::{Git, GitError};

/// The tree's own lock, a file of its own below [`LOCK_DIR`] (the per-path
/// locks there are named by an id of their path, which cannot be this).
const TREE_LOCK: &str = "tree.lock";

/// What a library repository never tracks: the tree's state (its staging, its
/// trash, its lock, its harp), its cache, and the secrets overlay (D-secrets).
const IGNORED: &str = "state/\ncache/\nsecrets/\n";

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

    /// The repository at `tree` made ctxloom's own: `git init`, its mark
    /// (`ctxloom.owned`, written here and nowhere else), a `.gitignore` for what
    /// is never the library's (`state/`, `cache/`, `secrets/`), and the files
    /// the library holds as its first revision. Whether it made one: a tree
    /// that has a repository already, a human's or its own, is left as it is.
    ///
    /// Every git command after the init is told the tree's own `.git` and work
    /// tree, and the init is checked to have made the tree's own repository,
    /// so a tree inside another repository (a dotfiles home) can never have
    /// its commands answered by the enclosing one. The tree is built in a
    /// directory nobody reads yet ([`GitLibraryVcs::create_library`]): a kill
    /// part-way leaves a directory that is thrown away, not a library.
    pub fn create_owned(&self, tree: &str) -> Result<bool, Failure> {
        let dir = Path::new(tree);
        if self.fs.symlink_metadata(&dir.join(".git")).is_ok() {
            return Ok(false);
        }
        self.fs
            .write_atomic(
                &dir.join(".gitignore"),
                IGNORED.as_bytes(),
                file_system::Perms::KeepOr(os::Mode::FILE),
            )
            .map_err(|e| -> Failure {
                Box::new(WorktreeError::LibraryVcs {
                    operation: "create".to_string(),
                    why: e.to_string(),
                })
            })?;
        self.mutating(
            "create",
            dir,
            &[],
            &["init", "--quiet", "--initial-branch=main"],
        )?;
        self.check_own_repository(dir)?;
        self.own(tree)?;
        let _locked = self.locked(dir)?;
        self.in_own_repository(dir, &["add", "-A", "--", "."], &[])?;
        let identity = self.identity(dir);
        self.in_own_repository(
            dir,
            &[
                "commit",
                "--quiet",
                "--no-verify",
                "--allow-empty",
                "-m",
                "ctxloom: the home library",
            ],
            &identity,
        )?;
        Ok(true)
    }

    /// The library at `library` made, whole, by one rename: built in a
    /// sibling directory (`<name>.new`, any left by a kill removed first)
    /// with its repository, its mark, its `.gitignore` and its first
    /// revision, then renamed into place. Whether it made one: a library that
    /// is there is left as it is.
    pub fn create_library(&self, library: &Path) -> Result<bool, Failure> {
        if self.fs.symlink_metadata(library).is_ok() {
            return Ok(false);
        }
        let staging = staging_of(library);
        let failed = |why: String| -> Failure {
            Box::new(WorktreeError::LibraryVcs {
                operation: "create".to_string(),
                why,
            })
        };
        if self.fs.symlink_metadata(&staging).is_ok() {
            self.fs
                .remove_dir_all(&staging)
                .map_err(|e| failed(e.to_string()))?;
        }
        self.fs
            .create_dir_all(&staging, os::Mode::from_bits(0o755))
            .map_err(|e| failed(e.to_string()))?;
        self.create_owned(&staging.display().to_string())?;
        self.fs
            .rename_noreplace(&staging, library)
            .map_err(|e| failed(e.to_string()))?;
        Ok(true)
    }

    /// The tree's own repository, as `git init` just made it: the work tree
    /// git finds from the tree is the tree, whatever encloses it.
    fn check_own_repository(&self, tree: &Path) -> Result<(), Failure> {
        let top = self.run("create", tree, &["rev-parse", "--show-toplevel"])?;
        let same = matches!(
            (self.fs.canonicalize(Path::new(top.trim())), self.fs.canonicalize(tree)),
            (Ok(top), Ok(tree)) if top == tree
        );
        if same {
            Ok(())
        } else {
            Err(Box::new(WorktreeError::LibraryVcs {
                operation: "create".to_string(),
                why: format!(
                    "git made no repository at {}: its work tree is {}",
                    tree.display(),
                    top.trim()
                ),
            }))
        }
    }

    /// A mutating `git args` that names the tree's own `.git` and work tree, so
    /// no enclosing repository can answer it.
    fn in_own_repository(
        &self,
        tree: &Path,
        args: &[&str],
        config: &[String],
    ) -> Result<String, Failure> {
        let git_dir = tree.join(".git").display().to_string();
        let work_tree = tree.display().to_string();
        let mut full = vec![
            "--git-dir",
            git_dir.as_str(),
            "--work-tree",
            work_tree.as_str(),
        ];
        full.extend(args);
        self.mutating("create", tree, config, &full)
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
        self.mutating(
            "own",
            Path::new(tree),
            &[],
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

    /// The `core.hooksPath` of a mutating call: the host's null device, a
    /// directory that holds no hook and that no one can write one into, so no
    /// hook of any kind (the repository's, `post-commit`, `post-merge`, or a
    /// global one) runs inside a daemon's write.
    fn no_hooks() -> &'static str {
        match os::host().flavor() {
            os::Flavor::Unix => "/dev/null",
            _ => "NUL",
        }
    }

    /// `git args` in `tree` for a call that CHANGES the repository (a commit,
    /// a merge, an add): the ONE place the no-hooks policy is applied, so no
    /// mutating call can run without it. No hook of any kind runs (an
    /// unreachable `core.hooksPath`, which `--no-verify` does not stand in
    /// for) and nothing is signed, because a hook or a signing prompt would
    /// stall or run the human's code inside a daemon's write. `config` is
    /// further `-c key=value` pairs, `args` the subcommand and its own
    /// arguments (`--no-verify` among them where the subcommand takes it).
    fn mutating(
        &self,
        operation: &str,
        tree: &Path,
        config: &[String],
        args: &[&str],
    ) -> Result<String, Failure> {
        let hooks = format!("core.hooksPath={}", GitLibraryVcs::no_hooks());
        let mut full: Vec<&str> = vec!["-c", hooks.as_str(), "-c", "commit.gpgsign=false"];
        full.extend(config.iter().map(String::as_str));
        full.extend(args);
        self.run(operation, tree, &full)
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

/// The directory a library is built in before it is renamed into place: beside it, so the rename
/// stays on one filesystem.
fn staging_of(library: &Path) -> PathBuf {
    let mut name = library
        .file_name()
        .map_or_else(|| "library".into(), std::ffi::OsStr::to_os_string);
    name.push(".new");
    library.with_file_name(name)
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
            // Moving to the base rewrites the tree's files: under its lock,
            // as a commit is.
            let _locked = self.locked(dir)?;
            self.mutating(
                "open",
                dir,
                &[],
                &["merge", "--ff-only", "--no-verify", base.as_str()],
            )?;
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
        let dir = Path::new(tree);
        if !self.owned(dir) || change.paths.is_empty() {
            return Ok(None);
        }
        let _locked = self.locked(dir)?;
        let specs: Vec<String> = change.paths.iter().map(|path| literal(path)).collect();
        let mut status = vec!["status", "--porcelain", "--untracked-files=all", "--"];
        status.extend(specs.iter().map(String::as_str));
        if self.run("commit", dir, &status)?.trim().is_empty() {
            return Ok(None);
        }
        let mut add = vec!["add", "-A", "--"];
        add.extend(specs.iter().map(String::as_str));
        self.mutating("commit", dir, &[], &add)?;
        let mut message = format!(
            "{}\n\nCtxloom-Request: {}",
            change.subject, change.request_id
        );
        if let Some(run) = &change.run {
            message.push_str(&format!("\nCtxloom-Run: {run}"));
        }
        let identity = self.identity(dir);
        let mut commit = vec![
            "commit",
            "--quiet",
            "--no-verify",
            "--only",
            "-m",
            message.as_str(),
            "--",
        ];
        commit.extend(specs.iter().map(String::as_str));
        self.mutating("commit", dir, &identity, &commit)?;
        Ok(self.head(dir))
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
        // The fast-forward rewrites the PRIMARY checkout's files, which may
        // be a human's: only a repository ctxloom owns is ever moved. The
        // locks are the run's tree's, then the primary's (a fixed order; a
        // run's tree is never another's primary).
        if !self.owned(&primary) {
            return Ok(Integrated::Unreachable);
        }
        let _own = self.locked(dir)?;
        let same = matches!(
            (self.fs.canonicalize(dir), self.fs.canonicalize(&primary)),
            (Ok(own), Ok(primary)) if own == primary
        );
        let _primary = if same {
            None
        } else {
            Some(self.locked(&primary)?)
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
        self.mutating(
            "integrate",
            &primary,
            &[],
            &["merge", "--ff-only", "--quiet", "--no-verify", rev],
        )?;
        Ok(self
            .head(&primary)
            .map_or(Integrated::Unreachable, Integrated::Integrated))
    }

    fn advance(&self, tree: &str, to: &Revision) -> Result<Revision, Failure> {
        let dir = Path::new(tree);
        if !self.owned(dir) {
            return Err(failed(
                "advance",
                &GitError::Said("not a repository ctxloom owns".to_string()),
            ));
        }
        let _locked = self.locked(dir)?;
        self.mutating(
            "advance",
            dir,
            &[],
            &["merge", "--ff-only", "--quiet", "--no-verify", to.as_str()],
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
        // `./` makes git resolve the path from the tree's own directory,
        // which is the repository's root only where ctxloom owns the
        // repository; a project's library is the `.ctxloom` of the human's.
        // A path that leaves the tree is none of the tree's files.
        if path.starts_with('/') || path.split('/').any(|part| part == "..") {
            return Ok(None);
        }
        let spec = format!("{}:./{path}", revision.as_str());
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
