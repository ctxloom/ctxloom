//! The command's shape.

use clap::{Arg, Command};

/// The noun.
pub const NOUN: &str = "store";

/// `store`: the user's one store, as the daemon holds it.
pub fn command() -> Command {
    Command::new(NOUN)
        .about("The user's store: every session, run and approval the daemon has recorded")
        .long_about(
            "The user's store is the one database the daemon keeps every recorded event in. \
             Only the daemon opens it: these verbs ask the daemon.",
        )
        .subcommand_required(true)
        .subcommand(export())
}

fn export() -> Command {
    Command::new("export")
        .about("Write the store to a new directory, for a later ctxloom to import")
        .long_about(
            "Ask the daemon to write the whole store to a new directory: every row as JSON \
             lines (store.jsonl), every stream folded as this build folds it (digest.jsonl), \
             the message descriptors the rows are read through (descriptors.binpb) and a \
             manifest naming each file with its size and SHA-256 (manifest.json, written \
             last). A ctxloom whose stored format has changed imports that directory into a \
             fresh store and checks each stream folds the same. The store is only read. \
             Refused, with nothing left behind: a directory that exists, a store this \
             build did not migrate, a message still waiting to be delivered, and a stream \
             written while the export ran.",
        )
        .after_help(
            "Examples:\n  ctxloom store export\n  ctxloom store export --to ~/backup/ctxloom-export",
        )
        .arg(
            Arg::new("to")
                .long("to")
                .value_name("DIR")
                .help("The new directory to write (default: ctxloom.db.export, beside the store)"),
        )
}
