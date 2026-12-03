//! The command's shape.

use clap::{Arg, Command};

/// The nouns this adds to the command line.
pub fn nouns() -> Vec<Command> {
    vec![key()]
}

fn project() -> Arg {
    Arg::new("project")
        .long("project")
        .value_name("PROJECT")
        .help("The project whose key this is about (this project when omitted)")
}

fn file(help: &'static str) -> Arg {
    Arg::new("file")
        .value_name("FILE")
        .required(true)
        .help(help)
}

fn key() -> Command {
    Command::new("key")
        .about("Move a project's seal key to and from a file")
        .long_about(
            "A project's seal key is what its sealed credentials open with. The daemon \
             holds it and moves it to and from a file you name: the key is never printed, \
             never logged and never passed on a command line.",
        )
        .subcommand(export())
        .subcommand(import())
}

fn export() -> Command {
    Command::new("export")
        .about("Write the project's seal key to a new file (mode 0600)")
        .long_about(
            "Write the project's seal key to FILE, a new file only: an existing file is \
             refused, never overwritten. A project with no key is refused; export makes \
             none. The answer names the key by its public id and never shows it.",
        )
        .after_help("Examples:\n  ctxloom key export ~/backup/demo.key\n  ctxloom key export --project demo ./demo.key")
        .arg(project())
        .arg(file("The new file the key is written to"))
}

fn import() -> Command {
    let command = Command::new("import")
        .about("Install a seal key from a file, when the project has none")
        .long_about(
            "Install the key in FILE (64 hex digits) as the project's, when the project has \
             no key. The same key again changes nothing; a different key is refused, and the \
             project's key is kept.",
        )
        .after_help("Examples:\n  ctxloom key import ~/backup/demo.key\n  ctxloom key import --project demo ./demo.key")
        .arg(project())
        .arg(file("The file holding the key"));
    replacing(command)
}

/// `--replace`: a `purge` build's alone.
#[cfg(feature = "purge")]
fn replacing(command: Command) -> Command {
    command.arg(
        Arg::new("replace")
            .long("replace")
            .action(clap::ArgAction::SetTrue)
            .help("Install the key over the project's own: what the old key sealed no longer opens (Not available in the default `ctxloom` build; this exists only in `ctxloom-purge`.)"),
    )
}

/// A plain build has no `--replace`: it is clap's unknown flag.
#[cfg(not(feature = "purge"))]
fn replacing(command: Command) -> Command {
    command
}
