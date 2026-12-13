//! `ctxloom library migrate`: the home's library files move into its library
//! directory (D-layout), the originals kept whole beside it. A host noun: it is
//! answered before any project or config is looked at, because a home that is
//! not migrated is exactly the one whose config refuses to read.

use std::io::Write;
use std::sync::Arc;

use clap::Command;
use cli_support::Exit;
use ctxloom_cli::{shaped, CliError, Failure};
use ctxloom_compose::migrate::{Migrated, Migration};
use ctxloom_compose::Wiring;
use ctxloom_presentation::{schema, Speaker};
use presentation::Render;
use process_env::EnvSnapshot;
use serde::Serialize;

/// The noun.
pub const NOUN: &str = "library";

schema!(
    /// `library migrate`'s value: what moved, what was split, where the originals are.
    MigratedSchema = "ctxloom.cli.v1.LibraryMigrated"
);

/// `library`: the home library, with its one verb.
pub fn noun() -> Command {
    shaped(
        Command::new(NOUN)
            .about("The home library: your own bundles, config and remotes")
            .subcommand(
                Command::new("migrate")
                    .about("Move the home library into <home>/library, keeping the originals whole")
                    .long_about(
                        "Move the home library into <home>/library, keeping the originals whole in \
                         <home>/library-pre-migrate with a manifest that says how to go back.\n\n\
                         An MCP server's secret values (its env and headers) are taken out of its \
                         file into <home>/library/secrets/<bundle>/<server>.yaml (mode 0600, not in \
                         git); the file keeps references. A secret can be carried only in env and \
                         headers: a reference in a server's `url` or `args` is refused when the \
                         bundle is read, because a launch seals only env and headers, so migrate \
                         leaves `url` and `args` as written and lists the servers that have them. \
                         Not available while a daemon is serving: run `ctxloom daemon stop` first.",
                    ),
            ),
    )
}

/// What the answer says: the migration's outcome.
#[derive(Serialize)]
struct Said<'a> {
    /// `migrated`, `already-migrated` or `nothing-to-migrate`.
    outcome: &'static str,
    moved: &'a [String],
    split: &'a [String],
    /// Servers whose `url` or `args` hold a value, left as written (a launch seals
    /// only env and headers).
    unsplit: &'a [String],
    backup: String,
    repository: bool,
    /// Whether this finished a migration an earlier run was cut off in.
    resumed: bool,
}

struct View(Migration);

impl Render for View {
    fn json(&self) -> impl Serialize + '_ {
        match &self.0 {
            Migration::Done(done) => Said {
                outcome: "migrated",
                moved: &done.moved,
                split: &done.split,
                unsplit: &done.unsplit,
                backup: done.backup.display().to_string(),
                repository: done.repository,
                resumed: done.resumed,
            },
            Migration::AlreadyMigrated => said_nothing("already-migrated"),
            Migration::NothingToMigrate => said_nothing("nothing-to-migrate"),
        }
    }

    fn text(&self, out: &mut dyn Write) -> std::io::Result<()> {
        match &self.0 {
            Migration::AlreadyMigrated => {
                writeln!(out, "the home library is already in its library directory")
            }
            Migration::NothingToMigrate => writeln!(out, "the home holds no library files to move"),
            Migration::Done(done) => text_of(done, out),
        }
    }
}

fn said_nothing(outcome: &'static str) -> Said<'static> {
    Said {
        outcome,
        moved: &[],
        split: &[],
        unsplit: &[],
        backup: String::new(),
        repository: false,
        resumed: false,
    }
}

fn text_of(done: &Migrated, out: &mut dyn Write) -> std::io::Result<()> {
    if done.resumed {
        writeln!(
            out,
            "finished a migration that an earlier run was cut off in"
        )?;
    }
    writeln!(
        out,
        "moved the home library into its library directory: {}",
        done.moved.join(", ")
    )?;
    if !done.split.is_empty() {
        writeln!(
            out,
            "took the secret values of the MCP servers {} out of their files, into the library's secrets/ (mode 0600; not in git)",
            done.split.join(", ")
        )?;
    }
    if !done.unsplit.is_empty() {
        writeln!(
            out,
            "left as written, because a secret can be carried only in env and headers: {}; if a secret is in one of them, move it to an env variable or a header",
            done.unsplit.join(", ")
        )?;
    }
    writeln!(
        out,
        "the originals are kept whole in {}, with a manifest that says how to go back; delete it when you no longer need that",
        done.backup.display()
    )?;
    if done.repository {
        writeln!(out, "the library is a git repository of ctxloom's own now")?;
    } else {
        writeln!(out, "the library is not a repository of ctxloom's own: its changes are not recorded as commits")?;
    }
    writeln!(out, "a ctxloom daemon already running keeps the old layout in memory: `ctxloom daemon stop`, and the next command starts a new one")
}

/// Run `library migrate`.
pub fn run(
    env: &Arc<EnvSnapshot>,
    speaker: &Speaker<'_>,
    out: &mut dyn Write,
) -> Result<Exit, Failure> {
    let wiring = Wiring::new(Arc::clone(env)).map_err(|e| Failure::new(e, Exit::FAILED))?;
    let migrated =
        ctxloom_compose::migrate::run(&wiring).map_err(|e| Failure::new(e, Exit::FAILED))?;
    let view = View(migrated);
    speaker
        .document::<MigratedSchema, _>(out, &view.json(), |out| view.text(out))
        .map_err(|e| {
            Failure::new(
                CliError::Output {
                    detail: e.to_string(),
                },
                Exit::FAILED,
            )
        })?;
    Ok(Exit::OK)
}
