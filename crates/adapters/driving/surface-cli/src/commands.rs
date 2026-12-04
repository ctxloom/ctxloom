//! The setup commands' shape: nouns and verbs, flags and arguments.

use clap::{Arg, ArgAction, Command};

fn group(name: &'static str, about: &'static str) -> Command {
    Command::new(name)
        .about(about)
        .disable_help_subcommand(true)
        .subcommand_required(false)
        .arg_required_else_help(false)
}

/// The nouns this adds to the command line.
pub fn nouns() -> Vec<Command> {
    vec![manage(), materialize(), util()]
}

fn manage() -> Command {
    group("manage", "Manage the ctxloom harness in this project: uninstall, hooks, statusline")
        .subcommand(
            Command::new("uninstall")
                .about("Remove what ctxloom delivered into the project, for every engine"),
        )
        .subcommand(
            group("hooks", "Show the ctxloom hooks wired into each engine")
                .subcommand(
                    Command::new("list")
                        .about("List the hooks that will fire, per event, in their resolved order")
                        .arg(
                            Arg::new("event")
                                .long("event")
                                .value_name("EVENT")
                                .help("Report only this lifecycle event"),
                        )
                        .arg(
                            Arg::new("profile")
                                .long("profile")
                                .value_name("PROFILE")
                                .action(ArgAction::Append)
                                .help("Resolve against these profiles instead of the configured defaults (repeatable)"),
                        ),
                ),
        )
        .subcommand(
            group("statusline", "Enable or disable ctxloom's HUD statusline")
                .subcommand(
                    Command::new("install").about("Let ctxloom manage the HUD statusline (default)"),
                )
                .subcommand(
                    Command::new("uninstall")
                        .about("Stop managing the HUD statusline; keep your own"),
                ),
        )
}

fn materialize() -> Command {
    Command::new("materialize")
        .about("Write the profiles' surfaces at rest, as each engine's native files")
        .after_help("Examples:\n  ctxloom materialize dev --to out --engine claude-code\n  ctxloom materialize --release --surface commands --to out --engine mock")
        .arg(
            Arg::new("profiles")
                .value_name("PROFILE")
                .num_args(0..)
                .help("The profiles to deliver (the default agent's when none)"),
        )
        .arg(
            Arg::new("engine")
                .long("engine")
                .value_name("ENGINE")
                .action(ArgAction::Append)
                .help("Deliver for this engine (repeatable; the configured engines when none)"),
        )
        .arg(
            Arg::new("surface")
                .long("surface")
                .value_name("KIND[:DEST]")
                .action(ArgAction::Append)
                .help("Deliver only this kind: context, mcp, settings, hooks, commands, skills (repeatable)"),
        )
        .arg(
            Arg::new("to")
                .long("to")
                .value_name("DIR")
                .help("Write into this directory instead of the project's"),
        )
        .arg(
            Arg::new("release")
                .long("release")
                .action(ArgAction::SetTrue)
                .help("Take back exactly what the selected kinds delivered"),
        )
        .arg(
            Arg::new("yes")
                .short('y')
                .long("yes")
                .action(ArgAction::SetTrue)
                .help("Write the project directory when no --to is given"),
        )
        .arg(
            Arg::new("dry-run")
                .short('n')
                .long("dry-run")
                .action(ArgAction::SetTrue)
                .help("Plan and report; write nothing"),
        )
        .arg(
            Arg::new("diff")
                .long("diff")
                .value_name("FILE")
                .help("Compare the context as it would be written against this file, writing nothing"),
        )
}

fn util() -> Command {
    group("util", "Helpers other tools call (internal)")
        .hide(true)
        .subcommand(
            Command::new("config-write")
                .about("Guarded merge-write into a third-party config file (internal)")
                .arg(
                    Arg::new("file")
                        .long("file")
                        .value_name("PATH")
                        .required(true)
                        .help("Absolute, already-resolved path to the target .json config file"),
                ),
        )
}
