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
    /// The place it leads to, links followed: what is really mounted.
    pub real: PathBuf,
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

/// The places where the box has a temporary directory of its own: a mount there is hidden or hides, so it is left out.
pub(crate) const BOX_TEMPORARY: [&str; 4] = ["/tmp", "/var/tmp", "/run", "/dev/shm"];

/// A directory that passed every look, before the directories are compared with one another.
struct Passed {
    companion: String,
    named: String,
    real: PathBuf,
    inside: PathBuf,
    writable: bool,
}

/// Why a path cannot be given to the runtime as a mount: its syntax is `source=...,target=...`, and a control character ends a line.
fn unmountable(path: &str) -> bool {
    path.chars().any(|c| c == ':' || c == ',' || c.is_control())
}

/// The directories that `asks` name, judged: `own` are ctxloom's own directories, `made_of` the places (outside and inside) that the box
/// is made of besides and `temps` where the box has a temporary directory of its own. No ask stops the start: each that is not given is
/// named.
pub(crate) fn judge_asks(
    fs: &dyn Fs,
    asks: &[CompanionAsk],
    (own, made_of, temps): (&[PathBuf], &[PathBuf], &[PathBuf]),
) -> Given {
    // What is compared is what the places are, links followed; a place that is not there is compared as it is written.
    let real_of = |p: &PathBuf| fs.canonicalize(p).unwrap_or_else(|_| plain(p));
    let own: Vec<PathBuf> = own.iter().chain(&own_linked(fs, own)).cloned().collect();
    let made_of: Vec<PathBuf> = made_of
        .iter()
        .flat_map(|p| [plain(p), real_of(p)])
        .collect();
    let mut given = Given::default();
    let mut passed: Vec<Passed> = Vec::new();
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
            if unmountable(named) {
                given.not_mounted.push(left_out(
                    "the path holds a colon, a comma or a control character, which a mount cannot carry",
                ));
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
            if let Some(temp) = temps
                .iter()
                .find(|t| [plain(path), real.clone()].iter().any(|p| p.starts_with(t)))
            {
                given.not_mounted.push(left_out(&format!(
                    "the box has a temporary directory of its own at {}",
                    temp.display()
                )));
                continue;
            }
            if !fs.metadata(&real).is_ok_and(|m| m.kind == Kind::Dir) {
                given.not_mounted.push(left_out("it is not a directory"));
                continue;
            }
            passed.push(Passed {
                companion: ask.name.clone(),
                named: named.to_owned(),
                real,
                inside: plain(path),
                writable: dir.writable,
            });
        }
    }
    compare(&mut given, passed);
    // A directory before what lies in it: a mount over a mount point hides what was mounted before it.
    given.mounts.sort_by_key(|m| m.inside.components().count());
    given
}

/// The directories among themselves (any companion's): one asked twice is mounted once, and writable only if every ask says so; one that
/// lies in another that is writable is left out, since the outer mount holds it already and a "read-only" there would be untrue.
fn compare(given: &mut Given, passed: Vec<Passed>) {
    let mut kept: Vec<Passed> = Vec::new();
    for one in passed {
        if let Some(same) = kept.iter_mut().find(|k| k.real == one.real) {
            same.writable &= one.writable;
            given.not_mounted.push(format!(
                "not mounted: {} for {}, because the same directory is asked for twice; it is mounted once, and writable only where every ask says so",
                one.named, one.companion
            ));
            continue;
        }
        kept.push(one);
    }
    let writable: Vec<(PathBuf, PathBuf)> = kept
        .iter()
        .filter(|k| k.writable)
        .map(|k| (k.real.clone(), k.inside.clone()))
        .collect();
    for one in kept {
        let holder = writable.iter().find(|(real, inside)| {
            (one.real.starts_with(real) && one.real != *real)
                || (one.inside.starts_with(inside) && one.inside != *inside)
        });
        if let Some((_, inside)) = holder {
            given.not_mounted.push(format!(
                "not mounted: {} for {}, because it lies in {}, which is mounted writable and holds it already",
                one.named,
                one.companion,
                inside.display()
            ));
            continue;
        }
        given.listed.push(Listed {
            companion: one.companion,
            path: one.inside.clone(),
            real: one.real.clone(),
            writable: one.writable,
        });
        given.mounts.push(Mount {
            outside: one.real,
            inside: one.inside,
            write: one.writable,
        });
    }
}

/// ctxloom's own directories as they are when a link leads to them.
fn own_linked(fs: &dyn Fs, own: &[PathBuf]) -> Vec<PathBuf> {
    own.iter().filter_map(|p| fs.canonicalize(p).ok()).collect()
}

/// How a variable name is matched.
enum Name {
    Exactly(&'static str),
    Begins(&'static str),
    /// Ends with this, in either case.
    Ends(&'static str),
}

/// The variables that no companion may set in a box, each with the reason beside it: what decides how programs are found or loaded, whom
/// the agent talks to, or where its home, logins and version control are. What is the engine's own (its login, its settings) is said by
/// the engine's adapter (`AgentProgram::reserved_variables`), and what this box sets itself is never replaced (see the environment).
const REFUSED_VARIABLES: &[(Name, &str)] = &[
    (Name::Exactly("PATH"), "it decides how programs are found"),
    (
        Name::Exactly("HOME"),
        "it decides where the agent's home is",
    ),
    (
        Name::Exactly("SHELL"),
        "it decides which shell programs start",
    ),
    (Name::Exactly("ENV"), "it names a file that a shell runs"),
    (
        Name::Exactly("BASH_ENV"),
        "it names a file that a shell runs",
    ),
    (
        Name::Exactly("NODE_OPTIONS"),
        "it decides how node programs are loaded",
    ),
    (
        Name::Exactly("TMPDIR"),
        "it decides where temporary files are",
    ),
    (Name::Begins("LD_"), "it decides how programs are loaded"),
    (Name::Begins("DYLD_"), "it decides how programs are loaded"),
    (
        Name::Begins("GIT_"),
        "it decides where version control works and what it runs",
    ),
    (Name::Begins("SSH_"), "it decides where logins and keys are"),
    (
        Name::Begins("XDG_"),
        "it decides where the agent's files are",
    ),
    (Name::Begins("CTXLOOM_"), "it is ctxloom's own"),
    (Name::Ends("_PROXY"), "it decides whom the agent talks to"),
];

/// Why `name` with `value` cannot be set in a box by a companion: a name that decides what the box is (the table), one that the engine
/// keeps as its own (`engine`, prefixes), one that an environment cannot carry, or a value that cannot be.
pub(crate) fn variable_refusal(name: &str, value: &str, engine: &[&str]) -> Option<String> {
    let plain = !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !plain {
        return Some("the name is not one that an environment carries".to_owned());
    }
    if value.contains(['\0', '\n']) {
        return Some("the value holds a line end or a zero".to_owned());
    }
    if name == "CTXLOOM_PROJECT_ID" {
        return None;
    }
    if let Some(prefix) = engine.iter().find(|p| name.starts_with(**p)) {
        return Some(format!("it is the engine's own ({prefix}...)"));
    }
    REFUSED_VARIABLES.iter().find_map(|(how, why)| {
        let hit = match how {
            Name::Exactly(n) => name == *n,
            Name::Begins(p) => name.starts_with(p),
            Name::Ends(e) => name.to_ascii_uppercase().ends_with(e),
        };
        hit.then(|| (*why).to_owned())
    })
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
                let access = if l.writable { "writable" } else { "read-only" };
                match l.real == l.path {
                    true => format!("{} ({access})", l.path.display()),
                    false => format!(
                        "{} (really {}, {access})",
                        l.path.display(),
                        l.real.display()
                    ),
                }
            })
            .collect();
        line.push_str(&format!("; for {companion} {}", dirs.join(", ")));
    }
    line
}

#[cfg(test)]
#[path = "asks.test.rs"]
mod tests;
