//! The box's own repository (ISO-PROJECT-004): an agent in a container commits into a repository that is made for it, beside its
//! worktree, and version control outside never runs in it. It holds no history of its own but borrows the project's objects
//! (`alternates`), knows the project's branches and tags under their own names (`packed-refs`), starts from the worktree's index and
//! takes the project's configuration, hooks and lists of what to leave out. What the agent commits comes into the project only as a
//! stream that is checked (`bring.rs`).
//!
//! Everything here is made outside, before the box exists, by git under the contained policy and by files that this module writes; no
//! program of the project runs.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use container_ports::Mount;
use file_system::{Fs, Kind, Perms};
use git_cli::{Invocation, Runner};
use os::Mode;
use tree_ports::WorkerSite;

/// How many repositories the project may borrow from in a chain; git itself follows five.
const CHAIN_MAX: usize = 5;

/// The directory of the boxes' repositories: beside the worktrees, never inside them or inside a project.
pub(crate) fn boxes_dir(trees_dir: &Path) -> PathBuf {
    trees_dir.with_file_name("boxes")
}

/// What the making of a repository is given of the tree that is made beside it.
pub(crate) struct Parts<'a> {
    /// The project's version control directory, and the worktree's own directory in it.
    pub common: &'a Path,
    pub own: &'a Path,
    pub branch: &'a str,
    pub base: &'a str,
    /// What the repository leaves out of version control: the person's lists and the stand-ins, as the text of a file.
    pub exclude: &'a str,
}

/// What a later command needs to bring in what a repository holds, when the request that made it is gone: who made it, in which image,
/// and the tree and the branch that it belongs to. Written beside the repository, read by the next start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Record {
    pub owner: String,
    pub image: String,
    pub project: PathBuf,
    pub worker: String,
    pub branch: String,
    pub base: String,
    pub folder: PathBuf,
    pub common: PathBuf,
    pub trees_dir: PathBuf,
}

impl Record {
    pub(crate) fn site(&self) -> WorkerSite {
        WorkerSite {
            worker: self.worker.clone(),
            orchestrator_dir: self.project.clone(),
            trees_dir: self.trees_dir.clone(),
        }
    }

    fn of(text: &str, trees_dir: &Path) -> Option<Record> {
        let v: serde_json::Value = serde_json::from_str(text).ok()?;
        let s = |key: &str| v.get(key)?.as_str().map(str::to_owned);
        Some(Record {
            owner: s("owner")?,
            image: s("image")?,
            project: PathBuf::from(s("project")?),
            worker: s("worker")?,
            branch: s("branch")?,
            base: s("base")?,
            folder: PathBuf::from(s("folder")?),
            common: PathBuf::from(s("common")?),
            trees_dir: trees_dir.to_path_buf(),
        })
    }
}

/// The repository of one request: where it is, and what the box that has it is given besides.
#[derive(Clone, Debug)]
pub(crate) struct BoxRepository {
    dir: PathBuf,
    folder: PathBuf,
    common: PathBuf,
    /// The directories that the project borrows its objects from, which the repository reaches through the project's own.
    borrowed: Vec<PathBuf>,
}

impl BoxRepository {
    /// The repository of the request `site` names, as far as its places go: what it borrows is not known.
    pub(crate) fn named(site: &WorkerSite, common: PathBuf) -> BoxRepository {
        BoxRepository {
            dir: boxes_dir(&site.trees_dir).join(&site.worker),
            folder: site.folder(),
            common,
            borrowed: Vec::new(),
        }
    }

    /// The project's version control directory.
    pub(crate) fn common(&self) -> &Path {
        &self.common
    }

    /// The directory of the request's boxes: the repository, the file that names it and the record of what it is.
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    /// The repository itself: the box writes in it, and no git outside ever runs in it.
    pub(crate) fn path(&self) -> PathBuf {
        self.dir.join("repository")
    }

    /// The word that the repository is being taken away, and is to be only that from now on: it lies beside the directory of the boxes, not
    /// in it, so that the taking away does not take it first. It is written when all that the repository held is in the project.
    pub(crate) fn delete_mark(&self) -> PathBuf {
        let name = self.dir.file_name().unwrap_or_default().to_os_string();
        let mut file = name;
        file.push(".delete-only");
        self.dir
            .parent()
            .map_or_else(|| PathBuf::from(&file), |boxes| boxes.join(&file))
    }

    /// The file that names the repository, which lies over the worktree's `.git` inside the box.
    pub(crate) fn gitfile(&self) -> PathBuf {
        self.dir.join("gitfile")
    }

    /// Writes what a later command needs to bring this repository in.
    pub(crate) fn write_record(&self, fs: &Arc<dyn Fs>, record: &Record) -> Result<(), String> {
        let text = serde_json::json!({
            "owner": record.owner,
            "image": record.image,
            "project": record.project.display().to_string(),
            "worker": record.worker,
            "branch": record.branch,
            "base": record.base,
            "folder": record.folder.display().to_string(),
            "common": record.common.display().to_string(),
        })
        .to_string();
        write(fs, &self.dir.join("record.json"), text.as_bytes())
    }

    /// The records of the repositories that are in the directory of the boxes of `trees_dir`: those that have a readable one.
    pub(crate) fn records(fs: &Arc<dyn Fs>, trees_dir: &Path) -> Vec<Record> {
        let boxes = boxes_dir(trees_dir);
        let Ok(entries) = fs.read_dir(&boxes) else {
            return Vec::new();
        };
        let mut found: Vec<Record> = entries
            .iter()
            .filter(|e| e.kind == Kind::Dir)
            .filter_map(|e| {
                let text = fs
                    .read_to_string(&boxes.join(&e.name).join("record.json"))
                    .ok()?;
                Record::of(&text, trees_dir)
            })
            .collect();
        found.sort_by(|a, b| a.worker.cmp(&b.worker));
        found
    }

    /// Whether the repository is there.
    pub(crate) fn exists(&self, fs: &Arc<dyn Fs>) -> bool {
        fs.symlink_metadata(&self.path()).is_ok()
    }

    /// The project's refs as they were when the repository was made: what the box has of them at its start.
    pub(crate) fn start_refs(&self) -> PathBuf {
        self.dir.join("start-refs")
    }

    /// Makes the repository of the request `site` names. Nothing stays of a making that failed.
    pub(crate) fn make(
        fs: &Arc<dyn Fs>,
        git: &Runner,
        site: &WorkerSite,
        parts: &Parts<'_>,
    ) -> Result<BoxRepository, String> {
        let mut made = BoxRepository::named(site, parts.common.to_path_buf());
        if fs.symlink_metadata(&made.dir).is_ok() {
            return Err(format!(
                "{} is there already: the repository of an earlier request is not made over",
                made.dir.display()
            ));
        }
        match made.fill(fs, git, site, parts) {
            Ok(()) => Ok(made),
            Err(e) => {
                let _ = fs.remove_dir_all(&made.dir);
                Err(e)
            }
        }
    }

    fn fill(
        &mut self,
        fs: &Arc<dyn Fs>,
        git: &Runner,
        site: &WorkerSite,
        parts: &Parts<'_>,
    ) -> Result<(), String> {
        let project = site.orchestrator_dir.as_path();
        fs.create_dir_all(&self.dir, Mode::DIR)
            .map_err(|e| files(&self.dir, &e))?;
        let repository = self.path();
        let ask = Ask {
            git,
            dir: &self.dir,
        };
        // The repository has the project's kind of object names, and starts on the request's own branch.
        let format = ask.text(&["rev-parse", "--show-object-format"], project)?;
        let repository_arg = repository.display().to_string();
        let format_arg = format!("--object-format={format}");
        let branch_arg = format!("--initial-branch={}", parts.branch);
        ask.text(
            &[
                "init",
                "--quiet",
                "--bare",
                "--template=",
                &format_arg,
                &branch_arg,
                &repository_arg,
            ],
            &self.dir,
        )?;
        // What it borrows: the project's objects, and what the project itself borrows from, which the box must reach too.
        let objects = parts.common.join("objects");
        self.borrowed = borrowed_by(fs, &objects)?;
        write(
            fs,
            &repository.join("objects/info/alternates"),
            format!("{}\n", objects.display()).as_bytes(),
        )?;
        self.write_refs(fs, &ask, project)?;
        // The worktree's index, so that the first look at what changed does not read every file; and the project's shallow list.
        for (from, to) in [
            (parts.own.join("index"), repository.join("index")),
            (parts.common.join("shallow"), repository.join("shallow")),
        ] {
            if fs
                .symlink_metadata(&from)
                .is_ok_and(|m| m.kind == Kind::File)
            {
                write(fs, &to, &fs.read(&from).map_err(|e| files(&from, &e))?)?;
            }
        }
        // What is left out of version control, as a file of the repository and no variable of the box.
        let info = repository.join("info");
        fs.create_dir_all(&info, Mode::DIR)
            .map_err(|e| files(&info, &e))?;
        write(fs, &info.join("exclude"), parts.exclude.as_bytes())?;
        self.write_config(&ask, project, parts)?;
        // The file that names it, for the box to put over the worktree's own.
        write(
            fs,
            &self.gitfile(),
            format!("gitdir: {}\n", repository.display()).as_bytes(),
        )?;
        // What is brought in later goes against this, and a ref of ours on it keeps `git gc` from taking what the box borrows.
        ask.text(
            &["update-ref", &BoxRepository::in_ref(site), parts.base],
            project,
        )?;
        Ok(())
    }

    /// Branches and tags under their own names, as they are now: the repository's `packed-refs` and the list that is kept beside it.
    /// The person's stash and what ctxloom keeps are not listed.
    fn write_refs(&self, fs: &Arc<dyn Fs>, ask: &Ask<'_>, project: &Path) -> Result<(), String> {
        let listed = ask.text(
            &["for-each-ref", "--format=%(objectname) %(refname)"],
            project,
        )?;
        let mut refs = String::new();
        for line in listed.lines() {
            let name = line.split_once(' ').map_or("", |(_, name)| name);
            if name == "refs/stash" || name.starts_with("refs/ctxloom/") {
                continue;
            }
            refs.push_str(line);
            refs.push('\n');
        }
        // No trait is claimed for the file: git reads what it has to read (it peels a tag when asked) and sorts by itself.
        write(
            fs,
            &self.path().join("packed-refs"),
            format!("# pack-refs with: \n{refs}").as_bytes(),
        )?;
        write(fs, &self.start_refs(), refs.as_bytes())
    }

    /// The configuration: the project's hooks, the person's name, and the project as the remote that later branches come from. The
    /// project's own configuration is included last, so that what it says holds over these.
    fn write_config(&self, ask: &Ask<'_>, project: &Path, parts: &Parts<'_>) -> Result<(), String> {
        let config = self.path().join("config").display().to_string();
        let set = |key: &str, value: &str| -> Result<(), String> {
            ask.text(&["config", "--file", &config, key, value], ask.dir)
                .map(|_| ())
        };
        // Bare by git's own word for what it made; it has a worktree, whose `.git` file names it.
        set("core.bare", "false")?;
        let hooks = ask.text(
            &["rev-parse", "--path-format=absolute", "--git-path", "hooks"],
            project,
        )?;
        set("core.hooksPath", &hooks)?;
        for key in ["user.name", "user.email"] {
            if let Ok(value) = ask.text(&["config", "--get", key], project) {
                if !value.is_empty() {
                    set(key, &value)?;
                }
            }
        }
        set("remote.project.url", &parts.common.display().to_string())?;
        set(
            "remote.project.fetch",
            "+refs/heads/*:refs/remotes/project/*",
        )?;
        set(
            "include.path",
            &parts.common.join("config").display().to_string(),
        )
    }

    /// What the box has of the repository: the worktree's `.git` is the file that names it, the project's version control is there to
    /// be read as a whole and nothing of it is writable, and the repository itself is.
    pub(crate) fn mounts(&self) -> Vec<Mount> {
        let at = |p: PathBuf, write: bool| Mount {
            outside: p.clone(),
            inside: p,
            write,
        };
        let mut mounts = vec![at(self.common.clone(), false)];
        mounts.extend(self.borrowed.iter().cloned().map(|p| at(p, false)));
        mounts.push(at(self.path(), true));
        mounts.push(Mount {
            outside: self.gitfile(),
            inside: self.folder.join(".git"),
            write: false,
        });
        mounts
    }

    /// What the second box has: the project's version control, what it borrows from (looked at now: a repository that an earlier command
    /// left is read by a later one), and the repository; nothing writable, and no worktree.
    pub(crate) fn mounts_read_only(&self, fs: &Arc<dyn Fs>) -> Result<Vec<PathBuf>, String> {
        if self.common.as_os_str().is_empty() {
            return Err("the project's version control is not known".to_owned());
        }
        let mut all = vec![self.common.clone()];
        all.extend(borrowed_by(fs, &self.common.join("objects"))?);
        all.push(self.path());
        Ok(all)
    }

    /// The ref of the project that names where the bring-in last left the request's branch: what the branch may be found at, if nobody
    /// but the bring-in has committed on it.
    pub(crate) fn at_ref(site: &WorkerSite) -> String {
        format!("refs/ctxloom/at/{}", site.worker)
    }

    /// The ref of the project that names what was last brought in, and keeps what the box borrows from being taken by `git gc`.
    pub(crate) fn in_ref(site: &WorkerSite) -> String {
        format!("refs/ctxloom/in/{}", site.worker)
    }
}

fn files(path: &Path, e: &std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

fn write(fs: &Arc<dyn Fs>, at: &Path, bytes: &[u8]) -> Result<(), String> {
    fs.write_atomic(at, bytes, Perms::Exact(Mode::FILE))
        .map_err(|e| files(at, &e))
}

/// Git, asked of the project's own files (the person's, which the box cannot write): what it said, or why not. What the box wrote is
/// never read by git here.
struct Ask<'a> {
    git: &'a Runner,
    /// Where the repository's directory is: the place for commands that name a file.
    dir: &'a Path,
}

/// Files for the refs of a repository that ctxloom makes, whatever the person's own settings ask for: ctxloom writes them (`packed-refs`),
/// and the second box reads them. By the variable, which a git older than 2.45 ignores and which every newer one reads over the settings;
/// the option `--ref-format` is unknown to the older.
pub(super) const REFS_AS_FILES: (&str, &str) = ("GIT_DEFAULT_REF_FORMAT", "files");

impl Ask<'_> {
    fn text(&self, args: &[&str], dir: &Path) -> Result<String, String> {
        let extra = [(REFS_AS_FILES.0.into(), REFS_AS_FILES.1.into())];
        self.git
            .run(&Invocation {
                extra_env: &extra,
                ..Invocation::new(Some(dir), args)
            })
            .map(|ran| String::from_utf8_lossy(&ran.stdout).trim().to_owned())
            .map_err(|e| format!("git {}: {e:?}", git_cli::subcommand(args)))
    }
}

/// The directories that the objects directory `objects` borrows from, and those they borrow from in turn: each as the file system names
/// it, in order. A directory that cannot be found is no directory to borrow from, and the repository is not made.
fn borrowed_by(fs: &Arc<dyn Fs>, objects: &Path) -> Result<Vec<PathBuf>, String> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut pending = vec![objects.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let file = dir.join("info/alternates");
        let Ok(text) = fs.read_to_string(&file) else {
            continue;
        };
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let named = dir.join(line);
            let real = fs.canonicalize(&named).map_err(|e| {
                format!(
                    "the project borrows objects from {}, which cannot be reached ({e}); the box could not read them",
                    named.display()
                )
            })?;
            if found.contains(&real) {
                continue;
            }
            if found.len() >= CHAIN_MAX {
                return Err(format!(
                    "the project borrows objects through more than {CHAIN_MAX} directories"
                ));
            }
            found.push(real.clone());
            pending.push(real);
        }
    }
    Ok(found)
}

#[cfg(test)]
#[path = "repository.test.rs"]
mod tests;
