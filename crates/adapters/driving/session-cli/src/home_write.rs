//! The `home-write` noun: the predefined set of home writes a run is
//! enqueued with, and the user's narrowing of it.
//!
//! ```text
//! ctxloom home-write [list]
//! ctxloom home-write disable <entry>
//! ctxloom home-write enable <entry>
//! ```
//!
//! Each is a client of the user's daemon ([`daemon_api_client::HomeWrites`]).
//! A disabled entry is left out of the footprint of every run enqueued after;
//! a run already enqueued keeps what it has. Disabling or enabling an entry
//! twice changes nothing the second time.

use std::io::Write;

use clap::{Arg, ArgMatches, Command};
use daemon_api_client::HomeWrites;
use daemon_proto::{v1, v2};

use crate::error::CliFault;
use crate::run::{answer, call_failure, fault, Done, Failure};
use crate::text::Text;

/// The noun's name on the command line.
pub const NOUN: &str = "home-write";

/// What `home-write` was asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HomeWriteVerb {
    List,
    Disable(String),
    Enable(String),
}

/// The `home-write` noun, shaped for mounting on the command line.
pub fn noun() -> Command {
    let entry = || {
        Arg::new("entry")
            .required(true)
            .value_name("ENTRY")
            .help("The entry's name, as `home-write list` shows it")
    };
    Command::new(NOUN)
        .about("List the home writes a run is given, and turn one off or back on")
        .after_help(
            "Examples:\n  ctxloom home-write\n  ctxloom home-write disable distill-target\n  ctxloom home-write enable distill-target\n  ctxloom home-write list --format json",
        )
        .subcommand(
            Command::new("list")
                .about("List each home write: its operations, its limit and whether it is enabled")
                .after_help("Examples:\n  ctxloom home-write list\n  ctxloom home-write list --format json"),
        )
        .subcommand(
            Command::new("disable")
                .about("Leave an entry out of the footprint of every run enqueued from now on")
                .after_help("Examples:\n  ctxloom home-write disable distill-target")
                .arg(entry()),
        )
        .subcommand(
            Command::new("enable")
                .about("Give an entry you disabled back to the runs enqueued from now on")
                .after_help("Examples:\n  ctxloom home-write enable distill-target")
                .arg(entry()),
        )
}

/// The verb a parsed `home-write` line names; the bare noun lists.
pub fn verb_of(matches: &ArgMatches) -> HomeWriteVerb {
    let entry = |m: &ArgMatches| m.get_one::<String>("entry").cloned().unwrap_or_default();
    match matches.subcommand() {
        Some(("disable", m)) => HomeWriteVerb::Disable(entry(m)),
        Some(("enable", m)) => HomeWriteVerb::Enable(entry(m)),
        _ => HomeWriteVerb::List,
    }
}

/// Run `verb` on the user's `writes`; its answer to `out`.
pub fn home_write<W: HomeWrites>(
    verb: &HomeWriteVerb,
    writes: &W,
    speaker: &ctxloom_presentation::Speaker<'_>,
    out: &mut dyn Write,
) -> Result<Done, Failure> {
    // Time and I/O: the daemon is called over the network.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| {
            fault(CliFault::Runtime {
                ext_err_txt: e.to_string(),
            })
        })?;
    runtime.block_on(async {
        match verb {
            HomeWriteVerb::List => {
                let listed = writes.list_home_writes().await.map_err(call_failure)?;
                answer::<v2::ListHomeWritesResponse>(speaker, out, &listed, |out| {
                    listed_text(&listed, out)
                })?;
            }
            HomeWriteVerb::Disable(entry) | HomeWriteVerb::Enable(entry) => {
                let disabled = matches!(verb, HomeWriteVerb::Disable(_));
                let updated = writes
                    .update_home_write(entry, disabled)
                    .await
                    .map_err(call_failure)?;
                answer::<v2::UpdateHomeWriteResponse>(speaker, out, &updated, |out| {
                    updated_text(&updated, out)
                })?;
            }
        }
        Ok(Done::default())
    })
}

/// `home-write list` in text: one line an entry.
fn listed_text(listed: &v1::ListHomeWritesResponse, out: &mut dyn Write) -> std::io::Result<()> {
    for entry in &listed.home_writes {
        let (name, ops) = (entry.name.clone(), entry.ops.join(", "));
        let max_changes = u64::from(entry.max_changes);
        let line = match entry.disabled {
            false => Text::HomeWriteEnabled {
                name,
                ops,
                max_changes,
            },
            true => Text::HomeWriteDisabled {
                name,
                ops,
                max_changes,
            },
        };
        writeln!(out, "{}", line.said())?;
    }
    Ok(())
}

/// `home-write disable|enable` in text: where the entry stands now.
fn updated_text(updated: &v1::UpdateHomeWriteResponse, out: &mut dyn Write) -> std::io::Result<()> {
    let entry = updated.entry.clone();
    let line = match updated.disabled {
        false => Text::HomeWriteNowEnabled { entry },
        true => Text::HomeWriteNowDisabled { entry },
    };
    writeln!(out, "{}", line.said())
}

#[cfg(test)]
#[path = "home_write.test.rs"]
mod tests;
