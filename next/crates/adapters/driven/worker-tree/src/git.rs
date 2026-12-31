//! The few git questions the adapter asks, each answered in this crate's terms.

use std::path::{Path, PathBuf};

use git_cli::{Failure, Invocation, Ran, Runner};
use tree_ports::TreeError;

/// A git that is run in `dir`.
pub(crate) struct Git<'a> {
    pub runner: &'a Runner,
}

/// What a probe of a folder found.
pub(crate) enum Probe {
    /// Git cannot be run at all.
    GitMissing,
    /// Not in a work tree of a repository.
    NotARepository,
    /// In one: its top folder and the path of the probed folder below it.
    Inside { top: PathBuf, prefix: String },
}

pub(crate) fn fail(operation: &str, failure: Failure) -> TreeError {
    let why = match &failure {
        Failure::Exited { .. } => failure.said(),
        Failure::TimedOut(limit) => format!("it did not finish within {limit:?}"),
        Failure::Spawn(error) => error.to_string(),
    };
    TreeError::Git {
        operation: operation.to_string(),
        why,
    }
}

impl Git<'_> {
    /// Every command runs under the policy of the contained runner (`git_cli::Runner::contained`, which `GitWorkerTrees` makes of the
    /// one it is given): nothing of the repository, which an agent that works in it can write, is run.
    pub fn run(&self, dir: &Path, args: &[&str]) -> Result<Ran, Failure> {
        self.runner.run(&Invocation::new(Some(dir), args))
    }

    /// `args`' first line of output, or the failure as a [`TreeError`].
    pub fn line(&self, operation: &str, dir: &Path, args: &[&str]) -> Result<String, TreeError> {
        self.run(dir, args)
            .map(|ran| String::from_utf8_lossy(&ran.stdout).trim().to_string())
            .map_err(|f| fail(operation, f))
    }

    /// Whether a question whose answer is its exit status was answered yes.
    /// Only an exit is a no; a git that did not run is an error.
    pub fn yes(&self, operation: &str, dir: &Path, args: &[&str]) -> Result<bool, TreeError> {
        match self.run(dir, args) {
            Ok(_) => Ok(true),
            Err(Failure::Exited { .. }) => Ok(false),
            Err(f) => Err(fail(operation, f)),
        }
    }

    pub fn probe(&self, dir: &Path) -> Result<Probe, TreeError> {
        let ran = match self.run(
            dir,
            &[
                "rev-parse",
                "--is-inside-work-tree",
                "--show-toplevel",
                "--show-prefix",
            ],
        ) {
            Ok(ran) => ran,
            Err(f) if f.is_not_found() => return Ok(Probe::GitMissing),
            Err(Failure::Exited { .. }) => return Ok(Probe::NotARepository),
            Err(f) => return Err(fail("look for a repository", f)),
        };
        let text = String::from_utf8_lossy(&ran.stdout);
        let mut lines = text.lines();
        if lines.next() != Some("true") {
            return Ok(Probe::NotARepository);
        }
        let top = PathBuf::from(lines.next().unwrap_or_default());
        let prefix = lines.next().unwrap_or_default().to_string();
        Ok(Probe::Inside { top, prefix })
    }

    /// The paths under `dir`'s work tree that are changed, staged or new
    /// (ignored files are not), untracked folders that are repositories
    /// named as the folder.
    pub fn unsaved(&self, dir: &Path) -> Result<Vec<String>, TreeError> {
        let ran = self
            .run(
                dir,
                &[
                    "status",
                    "--porcelain=v1",
                    "-z",
                    "--untracked-files=all",
                    // A repository inside the tree is not entered: its configuration is the agent's to write (a filter in it would
                    // run); the caller names such a folder without a git.
                    "--ignore-submodules=all",
                ],
            )
            .map_err(|f| fail("read the status", f))?;
        Ok(paths_of_status(&ran.stdout))
    }
}

impl Git<'_> {
    /// The tracked files that git is told not to look at (`assume-unchanged`, `skip-worktree`): `git status` says nothing of a change
    /// in them. The tag of `ls-files -v` and the path, relative to `dir`: `S` and `s` are skip-worktree, a lower-case letter is
    /// assume-unchanged.
    pub fn not_looked_at(&self, dir: &Path) -> Result<Vec<(char, String)>, TreeError> {
        let ran = self
            .run(dir, &["ls-files", "-v", "-z"])
            .map_err(|f| fail("list the tracked files", f))?;
        Ok(ran
            .stdout
            .split(|b| *b == 0)
            .filter(|f| f.len() > 2)
            .filter_map(|f| {
                let tag = char::from(f[0]);
                let hidden = tag == 'S' || tag.is_ascii_lowercase();
                hidden.then(|| (tag, String::from_utf8_lossy(&f[2..]).into_owned()))
            })
            .collect())
    }

    /// The blob that the index holds for `path`, and the blob that the file in the folder would be.
    pub fn index_and_file(&self, dir: &Path, path: &str) -> Result<(String, String), TreeError> {
        let staged = self
            .run(dir, &["ls-files", "-s", "-z", "--", path])
            .map_err(|f| fail("read the index", f))?;
        let staged = String::from_utf8_lossy(&staged.stdout);
        let in_index = staged
            .split_whitespace()
            .nth(1)
            .unwrap_or_default()
            .to_owned();
        let in_folder = self.line("hash the file", dir, &["hash-object", "--", path])?;
        Ok((in_index, in_folder))
    }
}

impl Git<'_> {
    /// What version control ignores under `dir`, untracked: a folder that is ignored whole is one entry with a closing slash, any
    /// other ignored path is a file. Relative to `dir`.
    pub fn ignored(&self, dir: &Path) -> Result<Vec<String>, TreeError> {
        let ran = self
            .run(
                dir,
                &[
                    "ls-files",
                    "-z",
                    "--others",
                    "--ignored",
                    "--exclude-standard",
                    "--directory",
                ],
            )
            .map_err(|f| fail("list the ignored files", f))?;
        Ok(ran
            .stdout
            .split(|b| *b == 0)
            .filter(|f| !f.is_empty())
            .map(|f| String::from_utf8_lossy(f).into_owned())
            .collect())
    }
}

/// The paths of `git status --porcelain=v1 -z`: `XY path`, and after a rename
/// or a copy the path it came from, which is not named.
pub(crate) fn paths_of_status(out: &[u8]) -> Vec<String> {
    let mut paths = Vec::new();
    let mut fields = out.split(|b| *b == 0).filter(|f| !f.is_empty());
    while let Some(entry) = fields.next() {
        let text = String::from_utf8_lossy(entry);
        if text.len() < 4 {
            continue;
        }
        if matches!(text.as_bytes()[0], b'R' | b'C') || matches!(text.as_bytes()[1], b'R' | b'C') {
            fields.next();
        }
        paths.push(text[3..].to_string());
    }
    paths
}

/// The registered worktrees of a repository, their folders.
pub(crate) fn registered(listing: &[u8]) -> Vec<PathBuf> {
    listing
        .split(|b| *b == 0)
        .filter_map(|f| f.strip_prefix(b"worktree "))
        .map(|p| PathBuf::from(String::from_utf8_lossy(p).into_owned()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::paths_of_status;

    #[test]
    fn a_rename_names_the_new_path_only() {
        let out = b"R  new.txt\0old.txt\0?? u.txt\0 M a.txt\0";
        assert_eq!(paths_of_status(out), ["new.txt", "u.txt", "a.txt"]);
    }
}
