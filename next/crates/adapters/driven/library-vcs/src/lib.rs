//! The history of the home library that ctxloom made itself.
//!
//! ctxloom commits only there. A project's library is the user's to commit, and so is a home directory that is already under version
//! control: a repository is ctxloom's own only if ctxloom made it (its own git config says `ctxloom.owned`) and the library's folder is
//! its root. Anywhere else nothing is committed.
//!
//! The git calls run no hook, no filter and no watcher of a repository: the hooks path is the null device, the file system monitor is
//! off, and what is committed is made from the bytes that the change wrote, stored with `--no-filters` in an index of its own, so a
//! `.gitattributes` or a config of the repository can run nothing of the user's. Nothing is signed.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use coded_diagnostic::{code, Arg, Diagnostic};
use file_system::Fs;
use git_cli::{Invocation, Runner};
use process_env::EnvSnapshot;

/// This crate's own en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// The git config key that marks a repository as ctxloom's own.
const OWNED_KEY: &str = "ctxloom.owned";

/// What the library's repository never tracks: the tree's state (its staging, its trash, its locks and intents), its cache, and the
/// secrets that are kept beside it.
const IGNORED: &str = "state/\ncache/\nsecrets/\n";

/// Who a commit is made as.
const NAME: &str = "ctxloom";
const EMAIL: &str = "ctxloom@localhost";

/// Why the history could not be kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VcsError {
    Failed { operation: String, why: String },
}

impl Diagnostic for VcsError {
    fn code(&self) -> &str {
        match self {
            Self::Failed { .. } => code!("failed"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Self::Failed { operation, why } => vec![
                ("operation", operation.as_str().into()),
                ("why", why.as_str().into()),
            ],
        }
    }
}

impl fmt::Display for VcsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for VcsError {}

/// One file of a change, as it stands after it: its path below the library's folder, and whether it is there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    pub path: String,
    pub there: bool,
}

/// The history of a home library, over the git on the machine.
pub struct LibraryVcs {
    fs: Arc<dyn Fs>,
    runner: Runner,
}

impl LibraryVcs {
    /// The git on `PATH` of `env`, each call bounded by thirty seconds.
    pub fn new(fs: Arc<dyn Fs>, env: Arc<EnvSnapshot>) -> LibraryVcs {
        LibraryVcs {
            fs,
            runner: Runner::new("git", Duration::from_secs(30), env),
        }
    }

    /// The null device: a hooks path that holds no hook, and that nobody can write one into.
    fn no_hooks() -> &'static str {
        match os::host().flavor() {
            os::Flavor::Unix => "/dev/null",
            _ => "NUL",
        }
    }

    /// `git args` in `tree` for a call that changes the repository or reads it: the one place where the policy is applied, so that no
    /// call can run without it. `extra` are variables set after the scrub of the environment; `stdin` is what git is fed.
    fn git(
        &self,
        operation: &str,
        tree: &Path,
        args: &[&str],
        (extra, stdin): (&[(std::ffi::OsString, std::ffi::OsString)], Option<&[u8]>),
    ) -> Result<String, VcsError> {
        let hooks = format!("core.hooksPath={}", Self::no_hooks());
        let mut full: Vec<&str> = vec![
            "-c",
            hooks.as_str(),
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.attributesFile=/dev/null",
        ];
        full.extend(args);
        // No git config of the user or of the system counts: what ctxloom commits is made by ctxloom's own rules.
        let mut env: Vec<(std::ffi::OsString, std::ffi::OsString)> = extra.to_vec();
        env.push(("GIT_CONFIG_NOSYSTEM".into(), "1".into()));
        env.push(("GIT_CONFIG_GLOBAL".into(), Self::no_hooks().into()));
        let invocation = Invocation {
            dir: Some(tree),
            args: &full,
            stdin,
            extra_env: &env,
        };
        match self.runner.run(&invocation) {
            Ok(ran) => Ok(String::from_utf8_lossy(&ran.stdout).trim().to_string()),
            Err(e) => Err(VcsError::Failed {
                operation: operation.to_string(),
                why: match e.said().as_str() {
                    "" => format!("{e:?}"),
                    said => said.to_string(),
                },
            }),
        }
    }

    fn run(&self, operation: &str, tree: &Path, args: &[&str]) -> Result<String, VcsError> {
        self.git(operation, tree, args, (&[], None))
    }

    fn identity() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
        [
            ("GIT_AUTHOR_NAME", NAME),
            ("GIT_AUTHOR_EMAIL", EMAIL),
            ("GIT_COMMITTER_NAME", NAME),
            ("GIT_COMMITTER_EMAIL", EMAIL),
        ]
        .into_iter()
        .map(|(k, v)| (k.into(), v.into()))
        .collect()
    }

    /// Whether ctxloom owns the repository at `tree`: it made it (its own git config says so) and the folder is its root. A repository
    /// that anybody else made, at the folder or around it, is theirs.
    pub fn owned(&self, tree: &Path) -> bool {
        if self.fs.symlink_metadata(&tree.join(".git")).is_err() {
            return false;
        }
        let marked = self
            .run(
                "owned",
                tree,
                &["config", "--local", "--type=bool", "--get", OWNED_KEY],
            )
            .is_ok_and(|value| value == "true");
        if !marked {
            return false;
        }
        let Ok(top) = self.run("owned", tree, &["rev-parse", "--show-toplevel"]) else {
            return false;
        };
        match (
            self.fs.canonicalize(Path::new(&top)),
            self.fs.canonicalize(tree),
        ) {
            (Ok(top), Ok(tree)) => top == tree,
            _ => false,
        }
    }

    /// Makes the repository of a home library that ctxloom has just made, marks it as its own, and commits what is there. A folder
    /// that has a `.git` already is left as it is: whose it is, is for [`LibraryVcs::owned`] to say.
    pub fn create_owned(&self, tree: &Path) -> Result<bool, VcsError> {
        if self.fs.symlink_metadata(&tree.join(".git")).is_ok() {
            return Ok(false);
        }
        let failed = |e: std::io::Error| VcsError::Failed {
            operation: "create".to_string(),
            why: e.to_string(),
        };
        self.fs
            .write_atomic(
                &tree.join(".gitignore"),
                IGNORED.as_bytes(),
                file_system::Perms::KeepOr(os::Mode::FILE),
            )
            .map_err(failed)?;
        self.run(
            "create",
            tree,
            &["init", "--quiet", "--initial-branch=main"],
        )?;
        self.run("create", tree, &["config", "--local", OWNED_KEY, "true"])?;
        // The first revision holds what is there, made by the plumbing as every other.
        let files = self.files_below(tree, "");
        let kept: Vec<Kept> = files
            .into_iter()
            .map(|path| Kept { path, there: true })
            .collect();
        self.commit(tree, &kept, "ctxloom: the home library")?;
        Ok(true)
    }

    /// Every file of the folder that the repository would track, by path below `dir`.
    fn files_below(&self, tree: &Path, dir: &str) -> Vec<String> {
        let mut found = Vec::new();
        let here = if dir.is_empty() {
            tree.to_path_buf()
        } else {
            tree.join(dir)
        };
        let Ok(entries) = self.fs.read_dir(&here) else {
            return found;
        };
        for entry in entries {
            let name = entry.name.to_string_lossy().into_owned();
            let path = if dir.is_empty() {
                name.clone()
            } else {
                format!("{dir}/{name}")
            };
            if name == ".git"
                || path.starts_with("state")
                || path.starts_with("cache")
                || path.starts_with("secrets")
            {
                continue;
            }
            match entry.kind {
                file_system::Kind::Dir => found.extend(self.files_below(tree, &path)),
                file_system::Kind::File => found.push(path),
                _ => {}
            }
        }
        found.sort();
        found
    }

    /// The private index of one commit, in the repository's own folder, read from the last commit if there is one.
    fn index_path(tree: &Path) -> PathBuf {
        tree.join(".git").join("ctxloom-index")
    }

    /// One commit of `files` as they stand now, if the library's repository is ctxloom's own: none in a library that is not, and none
    /// for a change that left the repository as it was. The commit is made from the bytes read now, stored as objects without the
    /// repository's filters, in an index of its own, and the branch moved to it. The id of the commit, or none.
    pub fn commit(
        &self,
        tree: &Path,
        files: &[Kept],
        message: &str,
    ) -> Result<Option<String>, VcsError> {
        if !self.owned(tree) {
            return Ok(None);
        }
        let index = Self::index_path(tree);
        let _ = self.fs.remove_file(&index);
        let env = {
            let mut env = Self::identity();
            env.push(("GIT_INDEX_FILE".into(), index.clone().into_os_string()));
            env
        };
        let result = self.snapshot(tree, files, message, &env);
        let _ = self.fs.remove_file(&index);
        result
    }

    fn snapshot(
        &self,
        tree: &Path,
        files: &[Kept],
        message: &str,
        env: &[(std::ffi::OsString, std::ffi::OsString)],
    ) -> Result<Option<String>, VcsError> {
        let parent = self
            .run(
                "commit",
                tree,
                &["rev-parse", "--verify", "--quiet", "HEAD"],
            )
            .ok();
        match &parent {
            Some(_) => {
                self.git("commit", tree, &["read-tree", "HEAD"], (env, None))?;
            }
            None => {
                self.git("commit", tree, &["read-tree", "--empty"], (env, None))?;
            }
        }
        // What each file of the commit came to in the tree: its object, or none where it is gone.
        let mut entries: Vec<(&str, Option<String>)> = Vec::new();
        for file in files {
            let path = file.path.as_str();
            let bytes = match file.there {
                true => self.fs.read(&tree.join(path)).ok(),
                false => None,
            };
            match bytes {
                Some(bytes) => {
                    let object = self.git(
                        "commit",
                        tree,
                        &["hash-object", "-w", "--no-filters", "--stdin"],
                        (env, Some(bytes.as_slice())),
                    )?;
                    let info = format!("100644,{object},{path}");
                    self.git(
                        "commit",
                        tree,
                        &["update-index", "--add", "--cacheinfo", &info],
                        (env, None),
                    )?;
                    entries.push((path, Some(object)));
                }
                None => {
                    self.git(
                        "commit",
                        tree,
                        &["update-index", "--force-remove", "--", path],
                        (env, None),
                    )?;
                    entries.push((path, None));
                }
            }
        }
        let written = self.git("commit", tree, &["write-tree"], (env, None))?;
        if let Some(parent) = &parent {
            let before = self.run(
                "commit",
                tree,
                &["rev-parse", &format!("{parent}^{{tree}}")],
            )?;
            if before == written {
                return Ok(None);
            }
        }
        let mut args = vec!["commit-tree", written.as_str(), "-m", message];
        if let Some(parent) = &parent {
            args.extend(["-p", parent.as_str()]);
        }
        let commit = self.git("commit", tree, &args, (env, None))?;
        self.run("commit", tree, &["update-ref", "HEAD", &commit])?;
        self.bring_index(tree, &entries)?;
        Ok(Some(commit))
    }
}

impl LibraryVcs {
    /// The repository's own index is brought to the commit for the entries that the commit is about, and no others: what the person staged
    /// stays staged, and what she changed and did not stage stays a change. `update-index` and `read-tree` and not `add` or `reset`: those
    /// look at the files, and that is where a filter of the repository would run. An index that is not there is made from the commit.
    fn bring_index(&self, tree: &Path, entries: &[(&str, Option<String>)]) -> Result<(), VcsError> {
        if self.fs.symlink_metadata(&tree.join(".git/index")).is_err() {
            self.run("commit", tree, &["read-tree", "HEAD"])?;
            return Ok(());
        }
        for (path, object) in entries {
            match object {
                Some(object) => {
                    let info = format!("100644,{object},{path}");
                    self.run(
                        "commit",
                        tree,
                        &["update-index", "--add", "--cacheinfo", &info],
                    )?;
                }
                None => {
                    self.run(
                        "commit",
                        tree,
                        &["update-index", "--force-remove", "--", path],
                    )?;
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![Box::new(VcsError::Failed {
        operation: "commit".to_string(),
        why: "not a repository".to_string(),
    })]
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
