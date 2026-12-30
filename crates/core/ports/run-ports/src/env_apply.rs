//! An engine's environment templates applied (owner ruling 2026-11-27, task
//! folic-kennel): `engines.<e>.env` and `agents.<a>.env` are entries
//! `VARIABLE: "<template>"`; the launch resolves each over the caller's
//! environment, the project's `.env` and what ctxloom provides
//! ([`env_template::World`]) and sets the result on the command the engine
//! built, in the one place the retired permits were.
//!
//! - An entry whose reference is unset is OMITTED and its variable REMOVED
//!   from the command, even where the engine's allowlist passed the caller's
//!   own of that name (fail closed: a renamed key that is missing must never
//!   fall back to a different credential), and said by name.
//! - A name ctxloom sets for the engine itself is never replaced (ruling 78b:
//!   the denylist is DERIVED, [`owned_names`](crate::owned_names), never a
//!   list kept in step), and a `CTXLOOM_*` name is the run's own.
//! - The project's `.env` is read only once the project is trusted: with it
//!   held back, an entry that would have read it is left out and the run says
//!   the file was held back.
//! - No value is shown: what is said names variables and references.

use std::collections::{BTreeMap, BTreeSet};

use env_template::{Entry, World};

/// Something the launch said of the environment it made, by names alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ignored {
    /// An entry named a variable ctxloom sets for the engine: not replaced.
    Owned { variable: String },
    /// An entry's reference is unset: the entry is left out and `variable`
    /// removed from the engine's environment.
    Unset { variable: String, reference: String },
    /// The project's `.env` is held back until the project is trusted, and an
    /// entry would have read it.
    UntrustedDotenv,
    /// The caller's `variable`, a program's data directory, names ctxloom's
    /// own directory (a shell of the earlier ctxloom's): counted as not set,
    /// that program's own directory given instead. `value` is the directory
    /// it named, a path and no secret.
    DataDirSetAside { variable: String, value: String },
}

/// What the project's `.env` came to for this launch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dotenv<'a> {
    /// The file was not read or there is none: its references are unset.
    Absent,
    /// The project is not trusted: the file is not opened.
    HeldBack,
    /// The file, parsed.
    Read(&'a BTreeMap<String, String>),
}

/// What the plan read for a launch, owned: the project's `.env` entries its
/// templates reference alone (an entry of the file no template names never
/// reaches the launch, let alone an engine), and the text of each secret file
/// a `${file:PATH}` names, under [`env_template::file_key`] (the one map the
/// launch record seals, so a file's text is sealed as a `.env` value is). A
/// `Debug` shows names, never a value.
#[derive(Clone, Default, PartialEq, Eq)]
pub enum ProjectDotenv {
    /// Nothing read: no `.env` entry, no secret file.
    #[default]
    Absent,
    /// The project is not trusted: its `.env` was not opened. The secret
    /// files the trusted layers name are still read, and ride here.
    HeldBack(BTreeMap<String, String>),
    /// The referenced entries of the file, and the secret files' text.
    Read(BTreeMap<String, String>),
}

impl std::fmt::Debug for ProjectDotenv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProjectDotenv::Absent => f.write_str("Absent"),
            ProjectDotenv::HeldBack(entries) => f
                .debug_tuple("HeldBack")
                .field(&entries.keys().collect::<Vec<_>>())
                .finish(),
            ProjectDotenv::Read(entries) => f
                .debug_tuple("Read")
                .field(&entries.keys().collect::<Vec<_>>())
                .finish(),
        }
    }
}

impl ProjectDotenv {
    /// The borrowed view [`apply_env`] takes.
    pub fn view(&self) -> Dotenv<'_> {
        match self {
            ProjectDotenv::Absent => Dotenv::Absent,
            ProjectDotenv::HeldBack(_) => Dotenv::HeldBack,
            ProjectDotenv::Read(entries) => Dotenv::Read(entries),
        }
    }

    /// The entries read, when there are any.
    pub fn entries(&self) -> Option<&BTreeMap<String, String>> {
        match self {
            ProjectDotenv::Read(entries) => Some(entries),
            ProjectDotenv::HeldBack(files) if !files.is_empty() => Some(files),
            _ => None,
        }
    }

    /// `entries` of the file, with `files` (the secret files' text) among them.
    pub fn of(dotenv: ProjectDotenv, files: BTreeMap<String, String>) -> ProjectDotenv {
        match (dotenv, files.is_empty()) {
            (dotenv, true) => dotenv,
            (ProjectDotenv::Absent, false) => ProjectDotenv::Read(files),
            (ProjectDotenv::HeldBack(mut held), false) => {
                held.extend(files);
                ProjectDotenv::HeldBack(held)
            }
            (ProjectDotenv::Read(mut read), false) => {
                read.extend(files);
                ProjectDotenv::Read(read)
            }
        }
    }
}

/// Apply `entries` to `env`, a command's whole environment built from
/// `caller`'s: each resolved entry is set over what the engine passed through,
/// each unresolved one removed; `owned` (see [`owned_names`](crate::owned_names)) are
/// never replaced. What was left unsaid-by-success, by name.
pub fn apply_env(
    entries: &[Entry],
    world: &World<'_>,
    dotenv: Dotenv<'_>,
    env: &mut BTreeMap<String, String>,
    owned: &BTreeSet<String>,
) -> Vec<Ignored> {
    let mut said = Vec::new();
    let mut held_said = false;
    if let Some((variable, value)) = world.set_aside_data_dir() {
        if entries.iter().any(|e| e.template.reads_data_dir()) {
            said.push(Ignored::DataDirSetAside {
                variable: variable.to_string(),
                value,
            });
        }
    }
    for entry in entries {
        let variable = entry.variable.as_str();
        if owned.contains(variable) || variable.starts_with("CTXLOOM_") {
            said.push(Ignored::Owned {
                variable: variable.to_string(),
            });
            continue;
        }
        match entry.template.resolve(world) {
            Ok(value) => {
                env.insert(variable.to_string(), value);
            }
            Err(unset) => {
                env.remove(variable);
                let reads_the_file = unset.namespace == "dotenv" || unset.namespace == "env";
                if dotenv == Dotenv::HeldBack && reads_the_file {
                    if !held_said {
                        said.push(Ignored::UntrustedDotenv);
                        held_said = true;
                    }
                } else {
                    said.push(Ignored::Unset {
                        variable: variable.to_string(),
                        reference: unset.name,
                    });
                }
            }
        }
    }
    said
}

#[cfg(test)]
#[path = "env_apply.test.rs"]
mod tests;
