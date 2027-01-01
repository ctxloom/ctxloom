//! The worktree of a one-off request in a container: made from the last commit before the box is made, what the box has of it (the
//! tree writable, version control's directory read-only but where commits go, the assistants' and ctxloom's own files read-only), and what
//! becomes of it at the end: it goes with its branch when nothing changed in it and nothing was committed, else both stay and are named.
//!
//! The tree itself is the port's (`tree-ports`); this is what a box needs of it. Nothing here runs a program of the project: git runs
//! under the contained policy, and nothing is followed that leads out of the tree.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use container_ports::Mount;
use file_system::{Fs, Kind, Perms};
use git_cli::{Invocation, Runner};
use os::Mode;
use tree_ports::{
    Closed, IgnoredRule, KeptBecause, NoTree, Placement, TreeAnswer, WorkerSite, WorkerTree,
    WorkerTrees,
};

use super::repository::{boxes_dir, BoxRepository, Parts, Record};

/// What ctxloom keeps at the root of a project, besides the files of the assistants' own settings (the programs say those): an agent in
/// a container may not change them. Each is mounted read-only onto itself, and a missing one has an empty stand-in in its place (a file,
/// or a directory for the ones that are one).
fn protected() -> Vec<program_ports::ProtectedFile> {
    let mut all = vec![program_ports::ProtectedFile {
        name: ".ctxloom",
        directory: true,
        needs_ignore_file: false,
    }];
    all.extend(crate::programs::protected_files());
    all
}

pub(crate) struct OneOffTree {
    site: WorkerSite,
    tree: WorkerTree,
    /// Version control's directory of the project, and the worktree's own directory in it.
    common: PathBuf,
    own: PathBuf,
    /// The stand-ins that were made, with whether each is a directory.
    stand_ins: Vec<(PathBuf, bool)>,
    /// The box's own repository, beside the tree: what the agent commits into.
    repository: BoxRepository,
    /// What the protected files that exist are, so that each is mounted as what it is.
    existing: Vec<(PathBuf, bool)>,
    /// The local branches there were when the tree was made, the tree's own not among them: a branch that is not among them is the
    /// request's, and what is committed on it is judged. None where that is not known (a tree found by its name alone).
    heads: Option<Vec<String>>,
}

/// What became of the tree at the end of the request.
#[derive(Debug)]
pub(crate) enum Ended {
    /// The tree and its branch are gone.
    Gone,
    /// One or both stay: the line that names them.
    Kept {
        line: String,
        #[allow(
            dead_code,
            reason = "the tests read it; what the person is told is the line"
        )]
        folder: PathBuf,
    },
}

/// The site of a request, with the short readable name (`swift-otter`) that its worktree and branch have: made by the one maker of
/// names that workers use, from the session's id, which stays where only ctxloom reads it. A name whose directory or branch is in use is
/// not taken.
pub(crate) fn free_site(
    fs: &Arc<dyn Fs>,
    git: &Runner,
    site: &WorkerSite,
) -> Result<WorkerSite, String> {
    let git = git.clone().contained();
    let taken = |name: &str| {
        let of = WorkerSite {
            worker: name.to_owned(),
            ..site.clone()
        };
        fs.symlink_metadata(&of.folder()).is_ok()
            // A repository that an earlier request left (it could not be brought in) is never made over.
            || fs
                .symlink_metadata(&boxes_dir(&site.trees_dir).join(name))
                .is_ok()
            || git
                .run(&Invocation::new(
                    Some(&site.orchestrator_dir),
                    &[
                        "rev-parse",
                        "--verify",
                        "--quiet",
                        &format!("refs/heads/{}", of.branch()),
                    ],
                ))
                .is_ok()
    };
    let worker = daemon_node::names::free_harp_name(site.worker.as_bytes(), 50, &taken)
        .map_err(|e| format!("a name for the worktree could not be made: {e}"))?;
    Ok(WorkerSite {
        worker,
        ..site.clone()
    })
}

/// The local branches of the project now, or none where they could not be listed.
fn heads_of(git: &Runner, project: &Path) -> Option<Vec<String>> {
    let ran = git
        .clone()
        .contained()
        .run(&Invocation::new(
            Some(project),
            &["for-each-ref", "--format=%(refname:short)", "refs/heads"],
        ))
        .ok()?;
    Some(
        String::from_utf8_lossy(&ran.stdout)
            .lines()
            .map(str::to_owned)
            .collect(),
    )
}

fn plural(n: usize, one: &str, many: &str) -> String {
    match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    }
}

impl OneOffTree {
    /// The tree of the request `site.worker`, from the commit the project is on. A project that has no version control, or no commit, is
    /// refused in words that name the commands that make them.
    pub(crate) fn make(
        trees: &dyn WorkerTrees,
        fs: &Arc<dyn Fs>,
        git: &Runner,
        site: &WorkerSite,
    ) -> Result<OneOffTree, String> {
        let tree = match trees.make(site, Placement::OwnTree) {
            Ok(TreeAnswer::Tree(tree)) => tree,
            Ok(TreeAnswer::NoTree(why)) => return Err(refusal(&why, &site.orchestrator_dir)),
            Err(e) => return Err(format!("the worktree could not be made: {e}")),
        };
        let own = own_directory(fs, &tree)?;
        let common = own
            .parent()
            .filter(|w| w.file_name().is_some_and(|n| n == "worktrees"))
            .and_then(Path::parent)
            .ok_or_else(|| {
                format!(
                    "the worktree's version-control directory {} is not under a directory `worktrees`",
                    own.display()
                )
            })?
            .to_path_buf();
        let mut made = OneOffTree {
            site: site.clone(),
            tree,
            common: common.clone(),
            own,
            stand_ins: Vec::new(),
            existing: Vec::new(),
            heads: heads_of(git, &site.orchestrator_dir),
            repository: BoxRepository::named(site, common),
        };
        if let Err(e) = made.prepare(fs) {
            made.take_stand_ins_away(fs);
            return Err(e);
        }
        // The repository comes last: it keeps the stand-ins out of version control, and a making that fails takes them away again.
        let exclude = made.exclude_text(fs, git);
        let parts = Parts {
            common: &made.common,
            own: &made.own,
            branch: &made.tree.branch,
            base: &made.tree.base,
            exclude: &exclude,
        };
        match BoxRepository::make(fs, git, site, &parts) {
            Ok(repository) => made.repository = repository,
            Err(e) => {
                made.take_stand_ins_away(fs);
                return Err(e);
            }
        }
        Ok(made)
    }

    /// Looks at each protected file, makes the stand-ins and the closed places, and writes the file that keeps the stand-ins out of version control inside.
    fn prepare(&mut self, fs: &Arc<dyn Fs>) -> Result<(), String> {
        let files = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
        // The agent works in the project's directory, which is below the tree's top when the project is in a subdirectory of its
        // repository; the programs read their files there. Both places are protected.
        let mut bases = vec![self.tree.folder.clone()];
        if self.tree.work_dir != self.tree.folder {
            bases.push(self.tree.work_dir.clone());
        }
        for dir in self.kept_in_place() {
            if !fs
                .symlink_metadata(&dir)
                .is_ok_and(|meta| meta.kind == Kind::Dir)
            {
                return Err(format!(
                    "{} in the worktree is a link or not a directory, and cannot be kept in place; it is not followed",
                    dir.display()
                ));
            }
        }
        let places: Vec<(program_ports::ProtectedFile, PathBuf)> = bases
            .iter()
            .flat_map(|base| protected().into_iter().map(move |f| (f, base.clone())))
            .collect();
        for (file, base) in places {
            let (name, directory) = (file.name, file.directory);
            let at = base.join(name);
            match fs.symlink_metadata(&at) {
                Ok(meta) if meta.kind == Kind::Dir && directory => {
                    self.existing.push((at, true));
                }
                Ok(meta) if meta.kind == Kind::File && !directory => {
                    self.existing.push((at, false));
                }
                // What is there is not what the program keeps under that name, or is a link that leads who knows where: it is not mounted
                // over, and the agent must not be left able to change it.
                Ok(_) => {
                    return Err(format!(
                        "{} in the worktree is a link or not what its name is for, and cannot be protected; it is not followed",
                        at.display()
                    ))
                }
                Err(_) => {
                    if directory {
                        fs.create_dir_all(&at, Mode::DIR).map_err(|e| files(&at, e))?;
                        if file.needs_ignore_file {
                            // The program does not start in a read-only directory of its own that has no `.gitignore`.
                            let ignore = at.join(".gitignore");
                            fs.write_atomic(&ignore, b"", Perms::Exact(Mode::FILE))
                                .map_err(|e| files(&ignore, e))?;
                        }
                    } else {
                        fs.write_atomic(&at, b"", Perms::Exact(Mode::FILE))
                            .map_err(|e| files(&at, e))?;
                    }
                    self.stand_ins.push((at, directory));
                }
            }
        }
        Ok(())
    }

    /// What git inside leaves out of version control, as the text of the repository's own `info/exclude`: the person's file for the
    /// repository, what the project's configuration names as its file of what to leave out, if it names one, and the stand-ins. The
    /// project's own `.git/info/exclude` is not touched: it is the person's, and every tree of the repository shares it.
    fn exclude_text(&self, fs: &Arc<dyn Fs>, git: &Runner) -> String {
        let mut out = String::new();
        let mut add = |text: &str| {
            out.push_str(text);
            if !text.is_empty() && !text.ends_with('\n') {
                out.push('\n');
            }
        };
        if let Ok(text) = fs.read_to_string(&self.common.join("info/exclude")) {
            add(&text);
        }
        let named = git
            .run(&Invocation::new(
                Some(&self.site.orchestrator_dir),
                &["config", "--get", "--type=path", "core.excludesFile"],
            ))
            .ok()
            .map(|ran| String::from_utf8_lossy(&ran.stdout).trim().to_owned())
            .filter(|n| !n.is_empty());
        if let Some(named) = named {
            let at = self.site.orchestrator_dir.join(named);
            if let Ok(text) = fs.read_to_string(&at) {
                add(&text);
            }
        }
        for (at, _) in &self.stand_ins {
            if let Ok(rest) = at.strip_prefix(&self.tree.folder) {
                add(&format!("/{}", rest.display()));
            }
        }
        out
    }

    /// What the next start needs to end this tree if the request is killed: what was made in it, and where it is.
    pub(crate) fn marker(&self) -> serde_json::Value {
        let list = |items: &[(PathBuf, bool)]| -> Vec<serde_json::Value> {
            items
                .iter()
                .map(|(path, dir)| serde_json::json!([path.display().to_string(), dir]))
                .collect()
        };
        serde_json::json!({
            "project": self.site.orchestrator_dir.display().to_string(),
            "worker": self.site.worker,
            "folder": self.tree.folder.display().to_string(),
            "work_dir": self.tree.work_dir.display().to_string(),
            "branch": self.tree.branch,
            "base": self.tree.base,
            "common": self.common.display().to_string(),
            "own": self.own.display().to_string(),
            "heads": self.heads,
            "stand_ins": list(&self.stand_ins),
        })
    }

    /// The tree that a marker describes; none for a marker that is not one.
    pub(crate) fn from_marker(v: &serde_json::Value, trees_dir: &Path) -> Option<OneOffTree> {
        let s = |key: &str| v.get(key)?.as_str().map(str::to_owned);
        let list = |key: &str| -> Option<Vec<(PathBuf, bool)>> {
            v.get(key)?
                .as_array()?
                .iter()
                .map(|item| {
                    Some((
                        PathBuf::from(item.get(0)?.as_str()?),
                        item.get(1)?.as_bool()?,
                    ))
                })
                .collect()
        };
        let site = WorkerSite {
            worker: s("worker")?,
            orchestrator_dir: PathBuf::from(s("project")?),
            trees_dir: trees_dir.to_path_buf(),
        };
        let tree = WorkerTree {
            folder: PathBuf::from(s("folder")?),
            work_dir: PathBuf::from(s("work_dir")?),
            branch: s("branch")?,
            base: s("base")?,
            left_out: Vec::new(),
        };
        let common = PathBuf::from(s("common")?);
        Some(OneOffTree {
            repository: BoxRepository::named(&site, common.clone()),
            site,
            tree,
            common,
            own: PathBuf::from(s("own")?),
            stand_ins: list("stand_ins")?,
            existing: Vec::new(),
            heads: v.get("heads").and_then(|h| {
                h.as_array()?
                    .iter()
                    .map(|n| n.as_str().map(str::to_owned))
                    .collect()
            }),
        })
    }

    /// The tree that a request meant to make, from its name alone: what is there of it, as far as it was made. None where nothing was
    /// made (no folder and no branch). The base is the one that the maker of trees wrote beside it; without it the commits are not counted
    /// and the tree stays.
    pub(crate) fn from_site(fs: &Arc<dyn Fs>, site: &WorkerSite) -> Option<OneOffTree> {
        let folder = site.folder();
        let there = fs.symlink_metadata(&folder).is_ok();
        let (own, common) = match own_directory_of(fs, &folder) {
            Some(own) => {
                let common = own
                    .parent()
                    .filter(|w| w.file_name().is_some_and(|n| n == "worktrees"))
                    .and_then(Path::parent)
                    .map(Path::to_path_buf)
                    .unwrap_or_default();
                (own, common)
            }
            None => (PathBuf::new(), PathBuf::new()),
        };
        let base = fs
            .read_to_string(&site.trees_dir.join(format!("{}.base", site.worker)))
            .map(|b| b.trim().to_owned())
            .unwrap_or_default();
        // A name that nothing of was made has nothing to end; a branch without a folder is for the end to find out.
        if !there && base.is_empty() && own.as_os_str().is_empty() {
            return None;
        }
        Some(OneOffTree {
            repository: BoxRepository::named(site, common.clone()),
            tree: WorkerTree {
                folder: folder.clone(),
                work_dir: folder,
                branch: site.branch(),
                base,
                left_out: Vec::new(),
            },
            site: site.clone(),
            common,
            own,
            stand_ins: Vec::new(),
            existing: Vec::new(),
            heads: None,
        })
    }

    /// The directory the agent works in: the tree's folder, or the subdirectory of it that the project's directory is.
    pub(crate) fn work_dir(&self) -> &Path {
        &self.tree.work_dir
    }

    /// What the start tells the person of the tree, for the standard error.
    pub(crate) fn lines(&self) -> Vec<String> {
        let base: String = self.tree.base.chars().take(8).collect();
        let mut lines = vec![format!(
            "worktree: branch {}, from commit {base}",
            self.tree.branch
        )];
        let left = self.tree.left_out.len();
        if left > 0 {
            let (n, is) = match left {
                1 => ("1 file".to_owned(), "is"),
                n => (format!("{n} files"), "are"),
            };
            lines.push(format!("not included: {n} that {is} not committed"));
        }
        lines
    }

    /// What the box has of the tree, each at the path it has outside but for the file that names its repository, a directory always
    /// before what lies in it.
    pub(crate) fn mounts(&self) -> Vec<Mount> {
        let at = |p: PathBuf, write: bool| Mount {
            outside: p.clone(),
            inside: p,
            write,
        };
        let mut mounts = vec![at(self.tree.folder.clone(), true)];
        // Every directory down to the working directory is a mount point of its own: a mount point cannot be moved or replaced from
        // inside the box, so the directory that the protected files lie in stays where they are mounted.
        mounts.extend(self.kept_in_place().into_iter().map(|dir| at(dir, true)));
        for (path, _) in self.existing.iter().chain(&self.stand_ins) {
            mounts.push(at(path.clone(), false));
        }
        // The project's version control as a whole read-only, the box's own repository, and the file that names it over `.git`.
        mounts.extend(self.repository.mounts());
        mounts
    }

    /// The directories between the tree's top and the working directory, the working directory last: none when the project is the
    /// repository's top.
    fn kept_in_place(&self) -> Vec<PathBuf> {
        let Ok(below) = self.tree.work_dir.strip_prefix(&self.tree.folder) else {
            return Vec::new();
        };
        let mut dir = self.tree.folder.clone();
        below
            .components()
            .map(|part| {
                dir.push(part);
                dir.clone()
            })
            .collect()
    }

    /// Whether every directory from the tree's top down to the one that holds `at` is a directory itself and no link, looked at without
    /// following one: a path through a link leads where a person's own files may be.
    fn path_is_plain(&self, fs: &Arc<dyn Fs>, at: &Path) -> bool {
        let Some(parent) = at.parent() else {
            return false;
        };
        let Ok(below) = parent.strip_prefix(&self.tree.folder) else {
            return false;
        };
        let mut dir = self.tree.folder.clone();
        let mut dirs = vec![dir.clone()];
        for part in below.components() {
            dir.push(part);
            dirs.push(dir.clone());
        }
        dirs.iter()
            .all(|d| fs.symlink_metadata(d).is_ok_and(|m| m.kind == Kind::Dir))
    }

    /// Takes the stand-ins away, as far as they are still what was made: a file that is empty, a directory that holds nothing or only
    /// the empty `.gitignore` that was put there. What is not that was changed by somebody, and is not ours to delete: it is named.
    /// Never called while the box lives: the end of the request has shown it gone first.
    fn take_stand_ins_away(&self, fs: &Arc<dyn Fs>) -> Vec<String> {
        let mut left = Vec::new();
        for (at, directory) in self.stand_ins.iter() {
            let Ok(meta) = fs.symlink_metadata(at) else {
                continue;
            };
            // What lies in the tree is reached by a path that is looked at for links first: through a link, what is found is not what was made.
            if at.starts_with(&self.tree.folder) && !self.path_is_plain(fs, at) {
                left.push(at.display().to_string());
                continue;
            }
            let as_made = match (directory, meta.kind) {
                (false, Kind::File) => meta.len == 0,
                (true, Kind::Dir) => fs.read_dir(at).is_ok_and(|entries| {
                    entries.iter().all(|e| {
                        e.name == ".gitignore"
                            && e.kind == Kind::File
                            && fs
                                .symlink_metadata(&at.join(&e.name))
                                .is_ok_and(|m| m.len == 0)
                    })
                }),
                _ => false,
            };
            if !as_made {
                left.push(at.display().to_string());
                continue;
            }
            let _ = match directory {
                true => fs.remove_dir_all(at),
                false => fs.remove_file(at),
            };
        }
        left
    }

    /// What the box could write in version control's directory (`logs`, `refs`, the worktree's own directory), looked at without following
    /// a link: a link or a file that is none (a socket, a pipe, a device) is taken away, itself and never what it leads to, and named;
    /// a directory where the branch's own ref belongs is named and stays. Nothing of version control runs on this tree before this has
    /// been done: its commands follow a link and would write or delete where it leads.
    fn look_at_version_control(&self, fs: &Arc<dyn Fs>) -> Vec<String> {
        let mut named = Vec::new();
        if self.common.as_os_str().is_empty() || self.own.as_os_str().is_empty() {
            return named;
        }
        let mut pending = vec![
            self.common.join("logs"),
            self.common.join("refs"),
            self.own.clone(),
        ];
        while let Some(dir) = pending.pop() {
            let Ok(entries) = fs.read_dir(&dir) else {
                continue;
            };
            for entry in entries {
                let path = dir.join(&entry.name);
                match entry.kind {
                    Kind::Dir => pending.push(path),
                    Kind::File => {}
                    Kind::Symlink | Kind::Other => {
                        // Only the entry itself goes: `remove_file` does not follow.
                        let gone = fs.remove_file(&path).is_ok();
                        named.push(format!(
                            "{} was not a plain file{}",
                            path.display(),
                            if gone {
                                ""
                            } else {
                                " and could not be taken away"
                            }
                        ));
                    }
                }
            }
        }
        let branch_ref = self.common.join("refs/heads").join(&self.tree.branch);
        if fs
            .symlink_metadata(&branch_ref)
            .is_ok_and(|meta| meta.kind == Kind::Dir)
        {
            named.push(format!("{} is a directory", branch_ref.display()));
        }
        named
    }

    /// An operation that was left half done in the worktree (a rebase, a series of picks, a merge, a bisect), named, with the commands that
    /// its list would run when somebody goes on: git runs an `exec` line of a rebase's list, and the box can write that list. Looked
    /// at as files; nothing here goes on or runs.
    fn half_done(&self, fs: &Arc<dyn Fs>) -> Option<String> {
        let found: Vec<&str> = [
            "rebase-merge",
            "rebase-apply",
            "sequencer",
            "MERGE_HEAD",
            "CHERRY_PICK_HEAD",
            "REVERT_HEAD",
            "BISECT_LOG",
        ]
        .into_iter()
        .filter(|name| {
            !self.own.as_os_str().is_empty() && fs.symlink_metadata(&self.own.join(name)).is_ok()
        })
        .collect();
        if found.is_empty() {
            return None;
        }
        let mut commands = Vec::new();
        for list in [
            "rebase-merge/git-rebase-todo",
            "rebase-merge/git-rebase-todo.backup",
            "sequencer/todo",
        ] {
            let Ok(text) = fs.read_to_string(&self.own.join(list)) else {
                continue;
            };
            for line in text.lines() {
                let word = line.split_whitespace().next().unwrap_or_default();
                if (word == "exec" || word == "x") && !commands.iter().any(|c| c == line.trim()) {
                    commands.push(shown(line.trim()));
                }
            }
        }
        let mut said = format!("an operation is half done in it ({})", found.join(", "));
        if !commands.is_empty() {
            said.push_str(&format!(
                "; its list holds commands that git runs when it goes on, look at them before you do: {}",
                commands.join("; ")
            ));
        }
        Some(said)
    }

    /// The end: the stand-ins go, and the tree goes with its branch if nothing changed in it and nothing was committed; else both stay
    /// and the line says where and what. `stays` is why the box's repository could not be brought in, if it could not: what it holds
    /// is not counted, so the tree stays whatever it shows, for the bring-in of the next start to come onto.
    pub(crate) fn end(
        self,
        trees: &dyn WorkerTrees,
        fs: &Arc<dyn Fs>,
        git: &Runner,
        ignored: &IgnoredRule,
        stays: Option<&str>,
    ) -> Ended {
        // The line names what the box wrote: it is shown through one function, whatever way the end took.
        match self.judge(trees, fs, git, ignored, stays) {
            Ended::Kept { line, folder } => Ended::Kept {
                line: crate::tell::visible(&line, LINE_MAX),
                folder,
            },
            gone => gone,
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "the end is one reading, in order, of what became of the tree"
    )]
    fn judge(
        self,
        trees: &dyn WorkerTrees,
        fs: &Arc<dyn Fs>,
        git: &Runner,
        ignored: &IgnoredRule,
        stays: Option<&str>,
    ) -> Ended {
        let found = self.look_at_version_control(fs);
        let changed = self.take_stand_ins_away(fs);
        let git = git.clone().contained();
        let branch = self.tree.branch.clone();
        let folder = self.tree.folder.clone();
        if let Some(why) = stays {
            return Ended::Kept {
                line: format!(
                    "kept: branch {branch} in {}, what the agent committed is not in it: {why}; its repository stays in {}",
                    folder.display(),
                    self.repository.path().display()
                ),
                folder,
            };
        }
        if !found.is_empty() {
            return Ended::Kept {
                line: format!(
                    "kept: branch {branch} in {}, not judged: what the agent put in version control's directory is not what belongs there ({}); links were taken away",
                    folder.display(),
                    found.iter().map(|f| shown(f)).collect::<Vec<_>>().join("; ")
                ),
                folder,
            };
        }
        let project = &self.site.orchestrator_dir;
        if let Some(said) = self.half_done(fs) {
            return Ended::Kept {
                line: format!(
                    "kept: branch {branch} in {}, not judged: {said}",
                    folder.display()
                ),
                folder,
            };
        }
        let count = |what: &str, extra: &[&str]| -> Option<usize> {
            let range = format!("{}..{what}", self.tree.base);
            let mut args = vec!["rev-list", "--count"];
            args.extend(extra);
            args.push(&range);
            git.run(&Invocation::new(Some(project), &args))
                .ok()
                .and_then(|ran| {
                    String::from_utf8_lossy(&ran.stdout)
                        .trim()
                        .parse::<usize>()
                        .ok()
                })
        };
        let kept = |why: String| Ended::Kept {
            line: format!("kept: branch {branch} in {}, {why}", folder.display()),
            folder: folder.clone(),
        };
        if !changed.is_empty() {
            return kept(format!(
                "not judged: what ctxloom put in place was changed and is not taken away: {}",
                changed
                    .iter()
                    .map(|c| shown(c))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        // What was committed anywhere that this request could commit: its own branch, wherever HEAD is, and every branch that is new.
        let own = count(&branch, &[]);
        let mut others: Vec<String> = Vec::new();
        let own_dir = format!("--git-dir={}", self.own.display());
        let own_there = !self.own.as_os_str().is_empty() && fs.symlink_metadata(&self.own).is_ok();
        let head_on = own_there
            .then(|| {
                git.run(&Invocation::new(
                    Some(project),
                    &[&own_dir, "symbolic-ref", "--quiet", "--short", "HEAD"],
                ))
                .ok()
                .map(|ran| String::from_utf8_lossy(&ran.stdout).trim().to_owned())
            })
            .flatten();
        if own_there && head_on.as_deref() != Some(branch.as_str()) {
            let range = format!("{}..HEAD", self.tree.base);
            let n = git
                .run(&Invocation::new(
                    Some(project),
                    &[&own_dir, "rev-list", "--count", &range],
                ))
                .ok()
                .and_then(|ran| {
                    String::from_utf8_lossy(&ran.stdout)
                        .trim()
                        .parse::<usize>()
                        .ok()
                });
            let on = head_on
                .as_deref()
                .map_or_else(|| "a detached head".to_owned(), shown);
            match n {
                Some(0) => {}
                Some(n) => others.push(format!(
                    "HEAD is on {on} with {}",
                    plural(n, "commit", "commits")
                )),
                None => others.push(format!("HEAD is on {on}, its commits could not be counted")),
            }
        }
        if let (Some(before), Some(now)) = (&self.heads, heads_of(&git, project)) {
            for name in now {
                if name == branch || before.contains(&name) {
                    continue;
                }
                let count = count(&name, &[]);
                let name = shown(&name);
                match count {
                    Some(0) => others.push(format!("new branch {name} with no commit")),
                    Some(n) => others.push(format!(
                        "new branch {name} with {}",
                        plural(n, "commit", "commits")
                    )),
                    None => others.push(format!(
                        "new branch {name}, its commits could not be counted"
                    )),
                }
            }
        }
        // A new branch with nothing on it is the agent's too: it is kept with the tree only when something else keeps it.
        let worth = |o: &String| !o.ends_with("with no commit");
        let commits = own;
        if others.iter().any(worth) {
            let mut said: Vec<String> = Vec::new();
            match commits {
                Some(0) => {}
                Some(n) => said.push(plural(n, "commit", "commits")),
                None => said.push("its commits could not be counted".to_owned()),
            }
            said.extend(others.iter().filter(|o| worth(o)).cloned());
            return kept(said.join("; "));
        }
        match commits {
            Some(0) => {}
            Some(n) => return kept(plural(n, "commit", "commits")),
            // What cannot be counted is not thrown away.
            None => return kept("its commits could not be counted".to_owned()),
        }
        match trees.close_with(&self.site, ignored) {
            Ok(Closed::Removed { .. } | Closed::AlreadyGone { .. }) => {
                // Nothing was committed (the count above), so the branch is where it began; it goes whatever the project's own HEAD is
                // on, which `-d` would hold against it. A tip that is not the base is not deleted.
                let tip = git
                    .run(&Invocation::new(
                        Some(project),
                        &[
                            "rev-parse",
                            "--verify",
                            "--quiet",
                            &format!("refs/heads/{branch}"),
                        ],
                    ))
                    .ok()
                    .map(|ran| String::from_utf8_lossy(&ran.stdout).trim().to_owned());
                let gone = match tip {
                    // No branch is no branch to keep.
                    None => true,
                    Some(tip) => {
                        tip == self.tree.base
                            && git
                                .run(&Invocation::new(Some(project), &["branch", "-D", &branch]))
                                .is_ok()
                    }
                };
                let _ = fs.remove_file(
                    &self
                        .site
                        .trees_dir
                        .join(format!("{}.base", self.site.worker)),
                );
                match gone {
                    true => Ended::Gone,
                    false => kept("no commit; the worktree is gone".to_owned()),
                }
            }
            Ok(Closed::Kept { because, .. }) => kept(format!("no commit, {}", why_kept(&because))),
            Err(e) => kept(format!(
                "no commit; it could not be taken back: {}",
                crate::tell::visible(&e.to_string(), 500)
            )),
        }
    }
}

impl OneOffTree {
    /// The tree's top.
    pub(crate) fn folder(&self) -> &Path {
        &self.tree.folder
    }

    /// What a later command needs to bring this tree's repository in: the request that owns it, and the image its second box is made from.
    pub(crate) fn record(&self, owner: &str, image: &str) -> Record {
        Record {
            owner: owner.to_owned(),
            image: image.to_owned(),
            project: self.site.orchestrator_dir.clone(),
            worker: self.site.worker.clone(),
            branch: self.tree.branch.clone(),
            base: self.tree.base.clone(),
            folder: self.tree.folder.clone(),
            common: self.common.clone(),
            trees_dir: self.site.trees_dir.clone(),
        }
    }

    /// The site of the request, with the name that its tree and its repository have.
    pub(crate) fn site(&self) -> &WorkerSite {
        &self.site
    }

    /// The request's branch, and the commit it started at.
    pub(crate) fn branch(&self) -> &str {
        &self.tree.branch
    }

    pub(crate) fn base(&self) -> &str {
        &self.tree.base
    }

    /// The box's own repository.
    pub(crate) fn repository(&self) -> &BoxRepository {
        &self.repository
    }
}

/// How many characters one name of the box's own may take in a line, and how many a whole line may.
const NAME_MAX: usize = 200;
const LINE_MAX: usize = 2000;

/// A name or a text that the box wrote, as it is shown.
fn shown(text: &str) -> String {
    crate::tell::visible(text, NAME_MAX)
}

fn why_kept(because: &KeptBecause) -> String {
    match because {
        KeptBecause::Unsaved { files } => {
            format!("{} not committed", plural(files.len(), "file", "files"))
        }
        KeptBecause::SmallIgnored { files } => format!(
            "{} that version control ignores",
            plural(files.len(), "small file", "small files")
        ),
        KeptBecause::DetachedCommits { head } => {
            format!("commits on a detached head at {}", shown(head))
        }
        KeptBecause::GitRefused { why } => crate::tell::visible(why, 500),
    }
}

/// The same as [`own_directory`] for a folder that may be half made: none when it cannot be read.
fn own_directory_of(fs: &Arc<dyn Fs>, folder: &Path) -> Option<PathBuf> {
    let text = fs.read_to_string(&folder.join(".git")).ok()?;
    let named = text
        .lines()
        .find_map(|l| l.strip_prefix("gitdir:"))
        .map(str::trim)?;
    fs.canonicalize(Path::new(named)).ok()
}

/// The directory of the worktree in version control's directory, as the file `.git` of the tree names it.
fn own_directory(fs: &Arc<dyn Fs>, tree: &WorkerTree) -> Result<PathBuf, String> {
    let file = tree.folder.join(".git");
    let text = fs
        .read_to_string(&file)
        .map_err(|e| format!("{}: {e}", file.display()))?;
    let named = text
        .lines()
        .find_map(|l| l.strip_prefix("gitdir:"))
        .map(str::trim)
        .ok_or_else(|| format!("{} does not name a directory", file.display()))?;
    fs.canonicalize(Path::new(named))
        .map_err(|e| format!("{named}: {e}"))
}

fn refusal(why: &NoTree, project: &Path) -> String {
    let there = project.display();
    match why {
        NoTree::NoVersionControl => format!(
            "{there} is not in a git repository, and an agent in a container works in a worktree of it; make one: git init && git add -A && git commit -m first"
        ),
        NoTree::NoCommitYet => format!(
            "{there} has no commit yet, and the worktree of an agent in a container starts at the last one; make one: git add -A && git commit -m first"
        ),
        NoTree::GitUnavailable => {
            "git cannot be run, and an agent in a container works in a worktree".to_owned()
        }
        NoTree::RoleSaysSameFolder => {
            "the role says to work in the same directory, which a container does not allow".to_owned()
        }
    }
}

#[cfg(test)]
#[path = "tree.test.rs"]
mod tests;
