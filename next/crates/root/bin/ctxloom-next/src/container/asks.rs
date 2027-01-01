//! What a companion asks for inside a box (ISO-WALL-005), judged at each start: its directories, which of them are given and which are
//! named and left out, and the variables that it names. ctxloom knows nothing of any companion; each works its paths out itself, for the
//! project at hand.
//!
//! A directory is given only for a companion that the person registered in her own settings. It is looked at with every link in it
//! followed before anything is decided, and what is mounted is the place that it leads to, at the path that the companion named. A
//! directory is refused, by name, when it is ctxloom's own, lies in it or holds it, and when it is, lies in or holds what the box is
//! made of (the worktree, the project's version control, the box's own repository, a protected file, the home): such a directory would
//! open what the wall shuts, or cover what is mounted read-only. A directory that is refused or is not there does not stop the start.
//!
//! What the box writes in a directory that it was given is written by the agent: nothing of ours outside follows a link in it, reads it
//! back or runs it. A companion's own program outside meets it as it meets any data of its own, and is its own to guard.

use std::path::{Path, PathBuf};

use container_ports::Mount;
use file_system::{Fs, Kind};

use crate::companions::By;

/// A directory that a companion asks for, as it wrote it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Asked {
    pub path: String,
    pub writable: bool,
}

/// What one companion asked for at this start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CompanionAsk {
    pub name: String,
    /// Who registered it: only the person's own registering gives directories.
    pub by: By,
    pub directories: Vec<Asked>,
    /// The variables and their values, by name.
    pub variables: Vec<(String, String)>,
}

/// A directory that is mounted, as the person is told of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Listed {
    pub companion: String,
    /// The path that the companion named, which is the path inside.
    pub path: PathBuf,
    pub writable: bool,
}

/// What came of the directories that were asked for.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Given {
    /// The mounts, a directory before what lies in it.
    pub mounts: Vec<Mount>,
    pub listed: Vec<Listed>,
    /// One line for each that was left out, with the reason.
    pub not_mounted: Vec<String>,
}

/// Whether `a` and `b` are the same place or one lies in the other.
fn overlap(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

/// `path` with `.` and `..` taken out by their words alone: where a path that cannot be looked at (it does not exist) would be.
fn plain(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// What makes a directory unfit, in the words that name it.
fn refusal(path: &Path, own: &[PathBuf], made_of: &[PathBuf]) -> Option<String> {
    for own in own {
        if path == own {
            return Some("it is ctxloom's own directory".to_owned());
        }
        if path.starts_with(own) {
            return Some("it lies in ctxloom's own directory".to_owned());
        }
        if own.starts_with(path) {
            return Some("it holds ctxloom's own directory".to_owned());
        }
    }
    for part in made_of {
        if overlap(path, part) {
            return Some(format!(
                "it is, holds or lies in {}, which the agent's worktree, its repository or its protected files are made of",
                part.display()
            ));
        }
    }
    None
}

/// The directories that `asks` name, judged: `own` are ctxloom's own directories and `made_of` the places (outside and inside) that the
/// box is made of besides.
pub(crate) fn judge_asks(
    fs: &dyn Fs,
    asks: &[CompanionAsk],
    own: &[PathBuf],
    made_of: &[PathBuf],
) -> Given {
    // What is compared is what the places are, links followed; a place that is not there is compared as it is written.
    let real_of = |p: &PathBuf| fs.canonicalize(p).unwrap_or_else(|_| plain(p));
    let own: Vec<PathBuf> = own.iter().chain(&own_linked(fs, own)).cloned().collect();
    let made_of: Vec<PathBuf> = made_of
        .iter()
        .flat_map(|p| [plain(p), real_of(p)])
        .collect();
    let mut given = Given::default();
    for ask in asks {
        for dir in &ask.directories {
            let path = Path::new(&dir.path);
            let named = dir.path.as_str();
            let left_out =
                |because: &str| format!("not mounted: {named} for {}, because {because}", ask.name);
            if ask.by == By::Project {
                given.not_mounted.push(left_out(&format!(
                    "only the project registers {}: register it in your own settings to have its directories",
                    ask.name
                )));
                continue;
            }
            if !path.is_absolute() {
                given.not_mounted.push(left_out("the path is not absolute"));
                continue;
            }
            let real = match fs.canonicalize(path) {
                Ok(real) => real,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    given.not_mounted.push(left_out("it does not exist"));
                    continue;
                }
                Err(e) => {
                    given
                        .not_mounted
                        .push(left_out(&format!("it cannot be looked at ({})", e.kind())));
                    continue;
                }
            };
            // The path as written and the place it leads to are each held to the rule: a link may lead into a place that is shut, and a
            // path that is written into one may lead out.
            let refused = [plain(path), real.clone()]
                .iter()
                .find_map(|p| refusal(p, &own, &made_of));
            if let Some(reason) = refused {
                given.not_mounted.push(format!(
                    "not mounted: {} was refused {named}, because {reason}",
                    ask.name
                ));
                continue;
            }
            if !fs.metadata(&real).is_ok_and(|m| m.kind == Kind::Dir) {
                given.not_mounted.push(left_out("it is not a directory"));
                continue;
            }
            given.mounts.push(Mount {
                outside: real,
                inside: plain(path),
                write: dir.writable,
            });
            given.listed.push(Listed {
                companion: ask.name.clone(),
                path: plain(path),
                writable: dir.writable,
            });
        }
    }
    // A directory before what lies in it: a mount over a mount point hides what was mounted before it.
    given.mounts.sort_by_key(|m| m.inside.components().count());
    given
}

/// ctxloom's own directories as they are when a link leads to them.
fn own_linked(fs: &dyn Fs, own: &[PathBuf]) -> Vec<PathBuf> {
    own.iter().filter_map(|p| fs.canonicalize(p).ok()).collect()
}

/// The line that a start says of what it mounted: the companions whose program is there, and for each that was given directories those,
/// each with whether the agent may change it.
pub(crate) fn mounted_line(names: &[&str], given: &Given) -> String {
    let mut line = format!("mounted: {}", names.join(", "));
    let mut by_companion: Vec<&str> = given.listed.iter().map(|l| l.companion.as_str()).collect();
    by_companion.sort_unstable();
    by_companion.dedup();
    for companion in by_companion {
        let dirs: Vec<String> = given
            .listed
            .iter()
            .filter(|l| l.companion == companion)
            .map(|l| {
                format!(
                    "{} ({})",
                    l.path.display(),
                    if l.writable { "writable" } else { "read-only" }
                )
            })
            .collect();
        line.push_str(&format!("; for {companion} {}", dirs.join(", ")));
    }
    line
}

#[cfg(test)]
#[path = "asks.test.rs"]
mod tests;
