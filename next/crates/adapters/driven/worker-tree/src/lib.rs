//! The git adapter of `tree-ports`: a worktree of its own for a child worker, on
//! a branch of its own, and its removal that never loses unsaved work.
//!
//! The tree of worker `S` is the folder `<trees_dir>/S`, on the branch
//! `ctxloom/S`, started at the commit the orchestrator is on. The commit is
//! also written to `<trees_dir>/S.base`, before the tree is made: a branch
//! that has moved on, a close that kept it, and a crash between the making
//! and the answer all answer the same base `[inferred]`.
//!
//! Never forced: no `--force`, no `branch -D`, no `worktree prune` (it would
//! clear the entries of worktrees that are not this worker's). Only this worker's
//! own entry is removed, by `git worktree remove` on its path.
//!
//! What is "unsaved" is what `git status` shows: changed, staged and new
//! files, a nested repository as its folder. Ignored files do not count as
//! unsaved, but small ones outside the build folders keep the folder too and
//! are named (an `IgnoredRule` says which folders are build output and how
//! large one file may be and still count as small); build output and larger
//! files go with it. Each file is judged by itself, never by a sum; what
//! cannot be read keeps the folder. Submodules are
//! not filled in a new tree (git does not), and one that is filled in keeps
//! its folder, because git refuses to remove a worktree that holds one.
//!
//! One caller at a time per worker: the supervisor that launches a child
//! serialises its own makes and closes.

mod git;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::{Fs, Perms};
use git_cli::{Failure, Runner};
use os::Mode;
use tree_ports::{
    valid_worker, Closed, IgnoredRule, KeptBecause, NoTree, Placement, TreeAnswer, TreeError,
    WorkerSite, WorkerTree, WorkerTrees,
};

use git::{fail, registered, Git, Probe};

/// The variables a git of the daemon is given: where to find programs and the person's own git configuration, and the language.
/// Nothing else of the daemon's environment: it may hold logins, and a repository can name a program (a filter, a helper) that
/// git then runs with what it was given `[inferred]`.
const KEPT: [&str; 10] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LANGUAGE",
    "TMPDIR",
    "TZ",
    "XDG_CONFIG_HOME",
    "GIT_EXEC_PATH",
];

/// `env` cut down to what git needs for the trees ([`KEPT`] and the locale's `LC_` variables).
pub fn clean_environment(env: &process_env::EnvSnapshot) -> process_env::EnvSnapshot {
    process_env::EnvSnapshot::from_parts(
        env.flavor(),
        env.cwd(),
        env.temp_dir().to_owned(),
        env.vars()
            .filter(|(k, _)| {
                let k = k.to_string_lossy();
                KEPT.contains(&k.as_ref()) || k.starts_with("LC_")
            })
            .map(|(k, v)| (k.to_owned(), v.to_owned())),
    )
}

/// Makes and closes worker trees with the git command line.
pub struct GitWorkerTrees {
    git: Runner,
    fs: Arc<dyn Fs>,
}

impl GitWorkerTrees {
    /// `git` is the runner every command goes through (its environment and
    /// time limit are the caller's; the policy is always the contained one); `fs` reads and writes the base records.
    pub fn new(git: Runner, fs: Arc<dyn Fs>) -> GitWorkerTrees {
        GitWorkerTrees {
            git: git.contained(),
            fs,
        }
    }

    fn git(&self) -> Git<'_> {
        Git { runner: &self.git }
    }

    fn files<T>(&self, path: &Path, r: std::io::Result<T>) -> Result<T, TreeError> {
        r.map_err(|e| TreeError::Files {
            path: path.display().to_string(),
            why: e.to_string(),
        })
    }

    /// The nearest existing folder at or above `dir`.
    fn existing_ancestor(&self, dir: &Path) -> Result<PathBuf, TreeError> {
        let mut at = dir;
        loop {
            if self.files(at, self.fs.exists(at))? {
                return Ok(at.to_path_buf());
            }
            match at.parent() {
                Some(up) => at = up,
                None => return Ok(at.to_path_buf()),
            }
        }
    }

    /// The files that version control ignores in `folder`, outside the build folders, that are no more than `rule.max_bytes` each:
    /// their paths, sorted, each once. Every file is judged by itself, so a large log beside a small key does not take the key
    /// with it. A folder that is ignored whole is walked; a link is one file of its own length, never followed. Git lists a file in
    /// an untracked folder at every level of it, which is why the paths are a set.
    fn small_ignored(
        &self,
        git: &Git<'_>,
        folder: &Path,
        rule: &IgnoredRule,
    ) -> Result<Vec<String>, TreeError> {
        let in_build_folder = |path: &str| {
            path.split('/')
                .any(|part| rule.build_folders.iter().any(|b| b == part))
        };
        let mut found: BTreeSet<String> = BTreeSet::new();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut pending: Vec<String> = git
            .ignored(folder)?
            .into_iter()
            .filter(|entry| !in_build_folder(entry))
            .collect();
        while let Some(entry) = pending.pop() {
            if !seen.insert(entry.trim_end_matches('/').to_owned()) {
                continue;
            }
            let path = folder.join(&entry);
            let meta = self.files(&path, self.fs.symlink_metadata(&path))?;
            if meta.kind == file_system::Kind::Dir {
                for child in self.files(&path, self.fs.read_dir(&path))? {
                    let name = child.name.to_string_lossy();
                    let joined = format!("{}/{name}", entry.trim_end_matches('/'));
                    if !in_build_folder(&joined) {
                        pending.push(joined);
                    }
                }
                continue;
            }
            if meta.len <= rule.max_bytes {
                found.insert(entry);
            }
        }
        Ok(found.into_iter().collect())
    }

    /// The files that were told to git as `assume-unchanged` or `skip-worktree` and that differ from the index now: `git status` does
    /// not show them, and `git worktree remove` takes them with the folder. A file that is not there is no change when it is skipped on
    /// purpose (a sparse checkout), and is one when it was only assumed unchanged. A link is taken to differ, as what is not read.
    fn changed_but_not_looked_at(
        &self,
        git: &Git<'_>,
        folder: &Path,
    ) -> Result<Vec<String>, TreeError> {
        let mut changed = Vec::new();
        for (tag, path) in git.not_looked_at(folder)? {
            let file = folder.join(&path);
            let Ok(meta) = self.fs.symlink_metadata(&file) else {
                // Not there: no change when it is skipped on purpose (a sparse checkout), a deletion when it was only assumed unchanged.
                if !matches!(tag, 'S' | 's') {
                    changed.push(path);
                }
                continue;
            };
            if meta.kind != file_system::Kind::File {
                changed.push(path);
                continue;
            }
            let (in_index, in_folder) = git.index_and_file(folder, &path)?;
            if in_index != in_folder {
                changed.push(path);
            }
        }
        changed.sort();
        Ok(changed)
    }

    /// The folders under `folder` that hold a `.git` of their own (a repository, or a file that names one), found without following a
    /// link and without running anything. The tree's own `.git` is not one.
    fn nested_repositories(&self, folder: &Path) -> Result<Vec<String>, TreeError> {
        let mut found = Vec::new();
        let mut pending = vec![folder.to_path_buf()];
        while let Some(dir) = pending.pop() {
            let entries = match self.fs.read_dir(&dir) {
                Ok(entries) => entries,
                // A folder that cannot be read is not entered by git either; the top of the tree must be readable.
                Err(_) if dir != folder => continue,
                Err(e) => {
                    return self
                        .files(&dir, Err::<Vec<file_system::Entry>, _>(e))
                        .map(|_| Vec::new())
                }
            };
            if dir != folder && entries.iter().any(|e| e.name == ".git") {
                if let Ok(rest) = dir.strip_prefix(folder) {
                    found.push(rest.display().to_string());
                }
                continue;
            }
            for entry in entries {
                if entry.kind == file_system::Kind::Dir && entry.name != ".git" {
                    pending.push(dir.join(&entry.name));
                }
            }
        }
        Ok(found)
    }

    /// Why the files in `folder` keep it, if they do: changes git shows, changes that git was told not to look at, and the small
    /// files that version control ignores. Nothing here is removed.
    fn kept_for_its_files(
        &self,
        git: &Git<'_>,
        folder: &Path,
        ignored: &IgnoredRule,
    ) -> Result<Option<KeptBecause>, TreeError> {
        let mut files = git.unsaved(folder)?;
        // A repository inside the tree is the agent's own, and its configuration is its to write: status does not go into it (see
        // `Git::unsaved`), so the walk below names it and the tree stays for the person to look at.
        for nested in self.nested_repositories(folder)? {
            if !files.iter().any(|f| f.trim_end_matches('/') == nested) {
                files.push(nested);
            }
        }
        if !files.is_empty() {
            files.sort();
            return Ok(Some(KeptBecause::Unsaved { files }));
        }
        // `git status` is silent on a file that was told not to be looked at.
        let files = self.changed_but_not_looked_at(git, folder)?;
        if !files.is_empty() {
            return Ok(Some(KeptBecause::Unsaved { files }));
        }
        if ignored.settings_unreadable {
            let some = git.ignored(folder)?;
            if !some.is_empty() {
                let named: Vec<&str> = some.iter().take(5).map(String::as_str).collect();
                return Ok(Some(KeptBecause::GitRefused {
                    why: format!(
                        "the settings could not be read, so what version control ignores here is kept ({}{})",
                        named.join(", "),
                        if some.len() > named.len() { ", ..." } else { "" }
                    ),
                }));
            }
        }
        // What cannot be read cannot be judged: the folder stays `[inferred]`.
        let files = match self.small_ignored(git, folder, ignored) {
            Ok(files) => files,
            Err(e) => {
                return Ok(Some(KeptBecause::GitRefused {
                    why: format!("the ignored files could not be read: {e}"),
                }))
            }
        };
        Ok((!files.is_empty()).then_some(KeptBecause::SmallIgnored { files }))
    }

    /// The trees' folder, made, real, and outside every repository.
    fn trees_dir(&self, site: &WorkerSite) -> Result<PathBuf, TreeError> {
        let near = self.existing_ancestor(&site.trees_dir)?;
        if let Probe::Inside { top, .. } = self.git().probe(&near)? {
            return Err(TreeError::TreesInRepository {
                dir: site.trees_dir.display().to_string(),
                repository: top.display().to_string(),
            });
        }
        self.files(
            &site.trees_dir,
            self.fs.create_dir_all(&site.trees_dir, Mode::DIR),
        )?;
        self.files(&site.trees_dir, self.fs.canonicalize(&site.trees_dir))
    }

    fn record_of(trees_dir: &Path, worker: &str) -> PathBuf {
        trees_dir.join(format!("{worker}.base"))
    }

    fn read_base(&self, record: &Path) -> Result<Option<String>, TreeError> {
        if !self.files(record, self.fs.exists(record))? {
            return Ok(None);
        }
        let text = self.files(record, self.fs.read_to_string(record))?;
        Ok(Some(text.trim().to_string()).filter(|c| !c.is_empty()))
    }

    fn write_base(&self, record: &Path, commit: &str) -> Result<(), TreeError> {
        let text = format!("{commit}\n");
        self.files(
            record,
            self.fs
                .write_atomic(record, text.as_bytes(), Perms::Exact(Mode::FILE)),
        )
    }

    /// The branch that stands checked out in the worker's tree: the one it is said to be on. Another than its own is refused with that
    /// branch as the reason, and nothing is changed.
    fn stands_on(
        git: &Git,
        site: &WorkerSite,
        folder: &Path,
        branch: &str,
    ) -> Result<String, TreeError> {
        let on_branch = match git.run(folder, &["symbolic-ref", "--quiet", "--short", "HEAD"]) {
            Ok(ran) => String::from_utf8_lossy(&ran.stdout).trim().to_owned(),
            Err(Failure::Exited { .. }) => String::new(),
            Err(f) => return Err(fail("read the branch of the tree", f)),
        };
        if on_branch == branch {
            return Ok(on_branch);
        }
        let why = if on_branch.is_empty() {
            format!("it stands on no branch, and not on {branch}")
        } else {
            format!("it stands on the branch {on_branch}, and not on {branch}")
        };
        Err(TreeError::Occupied {
            folder: folder.display().to_string(),
            worker: site.worker.clone(),
            branch: branch.to_owned(),
            why,
        })
    }

    /// The commit the worker's branch started at: the record if it names a
    /// commit the repository has, else where the branch and `head` part.
    fn base_of(
        &self,
        top: &Path,
        record: &Path,
        branch: &str,
        head: &str,
    ) -> Result<String, TreeError> {
        let git = self.git();
        if let Some(recorded) = self.read_base(record)? {
            let spec = format!("{recorded}^{{commit}}");
            if git.yes("check the recorded base", top, &["cat-file", "-e", &spec])? {
                return Ok(recorded);
            }
        }
        let base = git.line(
            "find the base of the branch",
            top,
            &["merge-base", branch, head],
        )?;
        self.write_base(record, &base)?;
        Ok(base)
    }
}

impl WorkerTrees for GitWorkerTrees {
    fn make(&self, site: &WorkerSite, placement: Placement) -> Result<TreeAnswer, TreeError> {
        self.make_at(site, placement, None)
    }

    fn make_at(
        &self,
        site: &WorkerSite,
        placement: Placement,
        commit: Option<&str>,
    ) -> Result<TreeAnswer, TreeError> {
        if !valid_worker(&site.worker) {
            return Err(TreeError::InvalidWorker {
                worker: site.worker.clone(),
            });
        }
        if placement == Placement::SameFolder {
            return Ok(TreeAnswer::NoTree(NoTree::RoleSaysSameFolder));
        }
        let git = self.git();
        let (top, prefix) = match git.probe(&site.orchestrator_dir)? {
            Probe::GitMissing => return Ok(TreeAnswer::NoTree(NoTree::GitUnavailable)),
            Probe::NotARepository => return Ok(TreeAnswer::NoTree(NoTree::NoVersionControl)),
            Probe::Inside { top, prefix } => (top, prefix),
        };
        // The commit it was told, or the one that the directory of the site is on.
        let wanted =
            commit.map_or_else(|| "HEAD^{commit}".to_owned(), |c| format!("{c}^{{commit}}"));
        let head = match git.run(&top, &["rev-parse", "--verify", "--quiet", &wanted]) {
            Ok(ran) => String::from_utf8_lossy(&ran.stdout).trim().to_string(),
            Err(Failure::Exited { .. }) => return Ok(TreeAnswer::NoTree(NoTree::NoCommitYet)),
            Err(f) => return Err(fail("read HEAD", f)),
        };
        let trees_dir = self.trees_dir(site)?;
        let folder = trees_dir.join(&site.worker);
        let branch = site.branch();
        let record = Self::record_of(&trees_dir, &site.worker);
        let left_out = git.unsaved(&top)?;

        let listing = git
            .run(&top, &["worktree", "list", "--porcelain", "-z"])
            .map_err(|f| fail("list the worktrees", f))?;
        let is_registered = registered(&listing.stdout).contains(&folder);
        let present = self.files(&folder, self.fs.exists(&folder))?;
        let ref_name = format!("refs/heads/{branch}");
        let branch_exists = git.yes(
            "look for the branch",
            &top,
            &["show-ref", "--verify", "--quiet", &ref_name],
        )?;

        let mut on_branch = branch.clone();
        let base = if is_registered && present {
            on_branch = Self::stands_on(&git, site, &folder, &branch)?;
            self.base_of(&top, &record, &branch, &head)?
        } else {
            if is_registered {
                // Deleted by hand: only this worker's own entry goes.
                git.run(&top, &["worktree", "remove", &folder.to_string_lossy()])
                    .map_err(|f| fail("clear the entry of the deleted folder", f))?;
            } else if present {
                return Err(TreeError::Occupied {
                    folder: folder.display().to_string(),
                    worker: site.worker.clone(),
                    branch,
                    why: "it is not a worktree of this repository".into(),
                });
            }
            let folder_arg = folder.to_string_lossy();
            if branch_exists {
                let base = self.base_of(&top, &record, &branch, &head)?;
                git.run(&top, &["worktree", "add", "--quiet", &folder_arg, &branch])
                    .map_err(|f| fail("add a worktree on the existing branch", f))?;
                base
            } else {
                self.write_base(&record, &head)?;
                git.run(
                    &top,
                    &[
                        "worktree",
                        "add",
                        "--quiet",
                        "-b",
                        &branch,
                        &folder_arg,
                        &head,
                    ],
                )
                .map_err(|f| fail("add a worktree on a new branch", f))?;
                head
            }
        };
        let work_dir = folder.join(prefix.trim_end_matches('/'));
        Ok(TreeAnswer::Tree(WorkerTree {
            folder,
            work_dir,
            branch: on_branch,
            base,
            left_out,
        }))
    }

    fn close(&self, site: &WorkerSite) -> Result<Closed, TreeError> {
        self.close_with(site, &IgnoredRule::default())
    }

    fn close_with(&self, site: &WorkerSite, ignored: &IgnoredRule) -> Result<Closed, TreeError> {
        if !valid_worker(&site.worker) {
            return Err(TreeError::InvalidWorker {
                worker: site.worker.clone(),
            });
        }
        let git = self.git();
        let branch = site.branch();
        let trees_dir = self.files(
            &site.trees_dir,
            if self.files(&site.trees_dir, self.fs.exists(&site.trees_dir))? {
                self.fs.canonicalize(&site.trees_dir)
            } else {
                Ok(site.trees_dir.clone())
            },
        )?;
        let folder = trees_dir.join(&site.worker);
        let kept = |because| {
            Ok(Closed::Kept {
                folder: folder.clone(),
                branch: branch.clone(),
                because,
            })
        };
        let folder_arg = folder.to_string_lossy().into_owned();

        if !self.files(&folder, self.fs.exists(&folder))? {
            if let Probe::Inside { top, .. } = git.probe(&site.orchestrator_dir)? {
                let listing = git
                    .run(&top, &["worktree", "list", "--porcelain", "-z"])
                    .map_err(|f| fail("list the worktrees", f))?;
                if registered(&listing.stdout).contains(&folder) {
                    git.run(&top, &["worktree", "remove", &folder_arg])
                        .map_err(|f| fail("clear the entry of the deleted folder", f))?;
                }
            }
            return Ok(Closed::AlreadyGone { folder, branch });
        }

        let Probe::Inside { top, .. } = git.probe(&folder)? else {
            return kept(KeptBecause::GitRefused {
                why: "it is not a git worktree".into(),
            });
        };
        if self.files(&top, self.fs.canonicalize(&top))? != folder {
            return kept(KeptBecause::GitRefused {
                why: "it is not the root of a git worktree".into(),
            });
        }
        if let Some(because) = self.kept_for_its_files(&git, &folder, ignored)? {
            return kept(because);
        }
        if !git.yes(
            "read the branch of the tree",
            &folder,
            &["symbolic-ref", "--quiet", "HEAD"],
        )? {
            let head = git.line("read HEAD", &folder, &["rev-parse", "HEAD"])?;
            let held = git.line(
                "look for the refs that hold HEAD",
                &folder,
                &[
                    "for-each-ref",
                    "--count=1",
                    "--format=%(refname)",
                    "--contains",
                    &head,
                    "refs/heads",
                    "refs/tags",
                    "refs/remotes",
                ],
            )?;
            if held.is_empty() {
                return kept(KeptBecause::DetachedCommits { head });
            }
        }
        match git.run(&folder, &["worktree", "remove", &folder_arg]) {
            Ok(_) => Ok(Closed::Removed { folder, branch }),
            Err(failure @ Failure::Exited { .. }) => kept(KeptBecause::GitRefused {
                why: failure.said(),
            }),
            Err(f) => Err(fail("remove the worktree", f)),
        }
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
