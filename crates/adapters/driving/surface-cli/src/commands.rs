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
    vec![util()]
}

/// The verbs this adds to the `project` noun, which the program's wiring
/// assembles from every crate that has one.
pub fn project_verbs() -> Vec<Command> {
    vec![materialize(), uninstall(), hooks(), statusline()]
}

fn yes(help: &'static str) -> Arg {
    Arg::new("yes")
        .short('y')
        .long("yes")
        .action(ArgAction::SetTrue)
        .help(help)
}

fn uninstall() -> Command {
    Command::new("uninstall")
        .about("Remove what ctxloom delivered into the project, for every engine")
        .long_about(
            "Take back exactly what an at-rest delivery wrote into the project, for every \
             engine: the empty plan over the ownership record. Without --yes this only \
             reports what it would remove.",
        )
        .after_help("Examples:\n  ctxloom project uninstall\n  ctxloom project uninstall --yes")
        .arg(yes("remove what the report shows"))
}

fn hooks() -> Command {
    Command::new("hooks")
        .about("List the hooks that will fire, per event, in their resolved order")
        .after_help("Examples:\n  ctxloom project hooks\n  ctxloom project hooks --event pre_tool")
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
        )
}

fn statusline() -> Command {
    Command::new("statusline")
        .about("Let ctxloom manage the HUD statusline (--undo: stop, keeping your own)")
        .after_help(
            "Examples:\n  ctxloom project statusline\n  ctxloom project statusline --undo --yes",
        )
        .arg(
            Arg::new("undo")
                .long("undo")
                .action(ArgAction::SetTrue)
                .help("stop managing the HUD statusline; keep your own"),
        )
        .arg(yes("apply the removal --undo reports"))
}

fn materialize() -> Command {
    Command::new("materialize")
        .about("Write the profiles' surfaces at rest, as each engine's native files")
        .after_help("Examples:\n  ctxloom project materialize dev --to out --engine claude-code\n  ctxloom project materialize --release --surface commands --to out --engine mock")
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
                .help("Write the project directory when no --to is given; without it that is only previewed"),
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
