//! The commands that look at the library: `role list|show`, `profile list|show`, `program list`, and `list|search|show` for fragments,
//! commands, skills and servers. Each reads the files in its own process and is done: no daemon is started or asked, no bus is reached,
//! and no program of the library (a companion, a hook, a server) is run to answer.
//!
//! What they print is the tables "Items of a library" and "What each command gives" of `docs/intent/interfaces/interfaces-design.md`:
//! JSON for a reader (the editor's extension, a script), a table for a person. A file of the library that cannot be read does not stop a
//! list: the rest is shown, and the file and the fault are named on standard error; the exit code is then 1 (the program's own: done is
//! 0, refused or failed is 1, written wrongly is 2).

pub mod bundles;
mod index;
pub mod items;
pub mod profiles;
mod roles;
mod shape;

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use clap::Subcommand;
use client_args::Flags;
use file_system::Fs;
use library_application::{Library, Notice};
use process_env::EnvSnapshot;
use worker_cli::plain;
use worker_host::Places;

use crate::error::{boxed, Failure, NextError};
use crate::library::Libraries;
use crate::real::libraries_of;

pub use items::Which;
pub use roles::run as roles_run;

#[derive(Subcommand)]
pub enum RoleCommand {
    /// Lists the roles of this folder: those of the project's library and your own, and why one could not be started now.
    List,
    /// Shows one role as a start would take it: what it runs, its prompts, and every item it is given, with where each comes from and what
    /// is left out, held back or missing. Nothing is started, and no program of a companion is run to say it.
    Show {
        /// The name of the role, as `role list` gives it.
        name: String,
    },
}

#[derive(Subcommand)]
pub enum ProfileCommand {
    /// Lists the profiles of the library.
    List,
    /// Shows one profile: as it is written, and as it works out.
    Show {
        /// The name of the profile, as `profile list` gives it.
        name: String,
    },
}

#[derive(Subcommand)]
pub enum BundleCommand {
    /// Shows one bundle: where it stands and what it is. A bundle of the project hides one of the same name that ctxloom brings.
    Show {
        /// The name of the bundle, as `bundle list` gives it.
        name: String,
    },
    /// Lists the bundles of the library, and says of one whose name is kept for companions that it is.
    List,
}

#[derive(Subcommand)]
pub enum ProgramCommand {
    /// Lists the programs that a role can name, and whether each was found on this machine.
    List,
}

/// What a command of a kind of item can do.
#[derive(Subcommand)]
pub enum ItemCommand {
    /// Lists the items, those of one bundle if it is named.
    List {
        /// Only the items of this bundle.
        #[arg(long)]
        bundle: Option<String>,
    },
    /// Finds items by a word of their name, or by a tag. Finding nothing is an answer, not a fault.
    Search {
        /// A word of the name.
        query: Option<String>,
        /// Only items that carry this tag.
        #[arg(long)]
        tag: Vec<String>,
    },
    /// Shows one item, by its reference or its name. With `--format text` it is the file, byte for byte; to a terminal, with what could
    /// steer a terminal made harmless.
    Show {
        /// The reference of the item, as the list gives it, or its name where only one item has it.
        reference: String,
    },
}

/// Where a command looks and how it answers.
pub struct Ctx<'a> {
    pub fs: &'a Arc<dyn Fs>,
    pub places: &'a Places,
    pub env: &'a EnvSnapshot,
    /// JSON, not a table.
    pub json: bool,
    /// Standard output is a terminal: what an author wrote is made harmless where it is shown as a whole.
    pub terminal: bool,
}

/// What a command found: what it prints, and the files it could not read, each with its fault.
#[derive(Default)]
pub struct Looked {
    pub out: Vec<u8>,
    pub faults: Vec<String>,
}

impl Looked {
    pub fn said(text: String) -> Looked {
        Looked {
            out: text.into_bytes(),
            faults: Vec::new(),
        }
    }

    /// Prints it: the answer to standard output, each fault to standard error, and 1 if there was a fault.
    pub fn print(mut self) -> Result<ExitCode, Failure> {
        // The same file is met by more than one of the library's readings: it is named once.
        let mut seen = std::collections::BTreeSet::new();
        self.faults.retain(|fault| seen.insert(fault.clone()));
        let mut stdout = std::io::stdout().lock();
        stdout
            .write_all(&self.out)
            .and_then(|()| stdout.flush())
            .map_err(|e| {
                boxed(NextError::OutputFailed {
                    ext_err_txt: e.to_string(),
                })
            })?;
        for fault in &self.faults {
            eprintln!("ctxloom-next: {}", plain::line(fault));
        }
        Ok(match self.faults.is_empty() {
            true => ExitCode::SUCCESS,
            false => ExitCode::FAILURE,
        })
    }
}

/// A library of this folder, opened afresh, with what the person's settings say.
pub(crate) struct Opened {
    pub libraries: Libraries,
    pub library: Library,
    pub app: PathBuf,
}

impl Ctx<'_> {
    pub(crate) fn folder(&self) -> Result<PathBuf, Failure> {
        self.env.cwd().map_err(|e| {
            boxed(NextError::WorkingDirectory {
                ext_err_txt: e.to_string(),
            })
        })
    }

    pub(crate) fn settings(&self) -> Result<worker_config::Settings, Failure> {
        worker_config::read_settings(self.fs.as_ref(), self.places.root()).map_err(boxed)
    }

    /// The library of this folder; where it has none, the error that says so.
    pub(crate) fn open(&self) -> Result<Opened, Failure> {
        let settings = self.settings()?;
        let folder = self.folder()?;
        let libraries = libraries_of(self.fs, self.env, "");
        let home = libraries.home_for(&settings.library_dir);
        let (library, app) = libraries.open(&folder, &home).ok_or_else(|| {
            boxed(NextError::NoProjectHere {
                folder: plain::line(&folder.display().to_string()),
            })
        })?;
        Ok(Opened {
            libraries,
            library,
            app,
        })
    }
}

/// A refusal of a start, in the words that a start says it in.
pub(crate) fn refusal_said(refusal: worker_ports::Refusal) -> String {
    let said = worker_cli::refusal(door_grpc::refused(refusal), &worker_cli::FixedZone(0));
    crate::messages::say(&said)
}

/// A refusal of a start, as the failure that says it.
pub(crate) fn refusal_failure(refusal: worker_ports::Refusal) -> Failure {
    boxed(worker_cli::refusal(
        door_grpc::refused(refusal),
        &worker_cli::FixedZone(0),
    ))
}

/// How the library is asked by a command that only looks: as a start asks, without trust.
pub(crate) fn flags() -> Flags {
    crate::library::flags()
}

/// The faults among what the library noticed: a file that could not be read, with what is wrong with it.
pub(crate) fn faults_of(library: &Library, notices: &[Notice]) -> Vec<String> {
    notices
        .iter()
        .filter_map(|notice| match notice {
            Notice::BundleSkipped {
                manifest, cause, ..
            } => Some(format!("{manifest}: {}", library.say(cause))),
            Notice::ProfileHookUnread {
                profile,
                at,
                detail,
            } => Some(format!("the profile {profile}: {at}: {detail}")),
            _ => None,
        })
        .collect()
}

/// The library's own error, as the failure that names the file where it knows it.
pub(crate) fn unreadable(
    library: &Library,
    e: &dyn coded_diagnostic::Diagnostic,
    file: &str,
) -> Failure {
    boxed(NextError::ProjectUnreadable {
        why: plain::line(&format!("{file}: {}", library.say(e))),
    })
}

/// A table for a person, or the JSON for a reader.
pub(crate) fn table_or_json(
    ctx: &Ctx<'_>,
    header: &[&str],
    cells: &[Vec<String>],
    json: Vec<serde_json::Value>,
    nothing: &str,
) -> String {
    match (ctx.json, cells.is_empty()) {
        (true, _) => worker_cli::pretty(&serde_json::Value::Array(json)),
        (false, true) => format!("{nothing}\n"),
        (false, false) => worker_cli::table(header, cells),
    }
}
