//! The command line's shape.

use clap::{Arg, ArgAction, Args, Command, Parser, Subcommand};

/// The program's name.
pub const PROG: &str = "ctxloom";

/// The command line.
#[derive(Parser, Debug)]
#[command(name = PROG, about = "Context for agents: bundles, profiles and sessions")]
pub struct Cli {
    #[command(flatten)]
    pub globals: Globals,
    #[command(subcommand)]
    pub command: Option<Verb>,
}

/// The flags every command takes.
#[derive(Args, Debug)]
pub struct Globals {
    /// The output format: json or text (json when stdout is not a terminal).
    /// Under json an invocation prints ONE document on stdout, `{tidemark,
    /// source, type, value, notes, error}`: the answer as `value`, what was
    /// noticed as `notes`, a failure as `error`; nothing else goes to stderr
    #[arg(long, global = true, value_name = "FORMAT", overrides_with = "format")]
    pub format: Option<String>,
    /// Degrade instead of failing: downgrade fatal startup findings (broken
    /// config, unresolvable profiles or bundles) to warnings
    #[arg(long, global = true)]
    pub degraded: bool,
    /// Run no registered companion: contribute none of their commands,
    /// hooks, MCP servers or context
    #[arg(long, global = true)]
    pub no_companions: bool,
    /// Override a config value for this invocation, repeatable (e.g.
    /// --config-set config.content_form=original)
    #[arg(long = "config-set", global = true, value_name = "PATH=VALUE", action = ArgAction::Append)]
    pub config_set: Vec<String>,
    /// The project root: `--root=<dir>` names it; omitted, `CTXLOOM_ROOT`,
    /// else the walk up to the git root. A bare `--root` is refused
    #[arg(
        long,
        global = true,
        value_name = "DIR",
        num_args = 0..=1,
        require_equals = true,
        default_missing_value = ""
    )]
    pub root: Option<String>,
    /// The data directory (the store, the daemon's directory, the user
    /// library): `--data-dir=<dir>` names it; omitted, `CTXLOOM_DATA_DIR`,
    /// else `.ctxloom` in the account's home
    #[arg(
        long,
        global = true,
        value_name = "DIR",
        value_parser = clap::builder::NonEmptyStringValueParser::new()
    )]
    pub data_dir: Option<String>,
    /// Exit 17 for a success that would change something (a dry run or a
    /// preview that would act) and 16 for any other success; without it
    /// every success exits 0
    #[arg(id = cli_support::DETAILED_EXITCODE, long = cli_support::DETAILED_EXITCODE, global = true)]
    pub detailed_exitcode: bool,
}

#[derive(Subcommand, Debug)]
pub enum Verb {
    /// Print the ctxloom version
    #[command(after_help = "Examples:\n  ctxloom version --format json")]
    Version,
    /// Generate the shell completion script
    #[command(
        after_help = "Examples:\n  ctxloom completion bash > /etc/bash_completion.d/ctxloom"
    )]
    Completion(CompletionArgs),
}

/// `completion`'s argument.
#[derive(Args, Debug)]
pub struct CompletionArgs {
    /// The shell to generate for
    #[arg(value_enum, value_name = "SHELL")]
    pub shell: clap_complete::Shell,
}

/// The command with its version flag (`--version`, long only: `-v` is
/// not a flag), and with no `help` command anywhere: help is `-h` and
/// `--help`, and a group given no command prints its own.
pub fn command(version: &str, nouns: Vec<Command>) -> Command {
    use clap::CommandFactory;
    let mut command = without_help_command(
        Cli::command()
            // The help says `ctxloom` whatever the program file is called
            // (`ctxloom.exe` on Windows), not argv[0]'s name.
            .bin_name(PROG)
            .version(version.to_string())
            .disable_version_flag(true)
            .arg_required_else_help(true)
            .arg(
                clap::Arg::new("version")
                    .long("version")
                    .help("Print the ctxloom version")
                    .action(ArgAction::Version),
            ),
    )
    // The root prints its usage when bare, whatever options it has of its own.
    .arg_required_else_help(true);
    // An extension's nouns arrive shaped: a group that lists when bare must not
    // be made to print its help.
    for noun in nouns {
        command = command.subcommand(noun);
    }
    without_global_options_below_the_root(command)
}

/// The global options in full on the root's help alone: every command still
/// accepts them, none but the root lists them. A global option reaches a
/// subcommand unless it declares that option itself, so each subcommand is
/// given a hidden copy of every global one.
fn without_global_options_below_the_root(command: Command) -> Command {
    let globals: Vec<Arg> = command
        .get_arguments()
        .filter(|arg| arg.is_global_set())
        .cloned()
        .collect();
    hide_below(command, &globals)
}

fn hide_below(command: Command, globals: &[Arg]) -> Command {
    let names: Vec<String> = command
        .get_subcommands()
        .map(|sub| sub.get_name().to_string())
        .collect();
    names.into_iter().fold(command, |command, name| {
        command.mut_subcommand(name, |sub| {
            let sub = globals
                .iter()
                .fold(sub, |sub, arg| sub.arg(arg.clone().hide(true)));
            hide_below(sub, globals)
        })
    })
}

/// A noun shaped as the command line shapes its own: no `help` command, and a
/// bare group that has a `list` verb running it (every bare noun lists),
/// where one without prints its usage. A command with arguments of its own
/// is a verb, and acts when bare.
pub fn shaped(command: Command) -> Command {
    without_help_command(command)
}

fn without_help_command(command: Command) -> Command {
    let names: Vec<String> = command
        .get_subcommands()
        .map(|c| c.get_name().to_string())
        .collect();
    let mut command = command;
    if !names.is_empty() {
        // A command with arguments of its own is a verb that takes
        // subcommands as well (`session asks [--session HARP]`): bare, it acts.
        let own: Vec<bool> = command
            .get_arguments()
            .filter(|arg| !arg.is_global_set() && arg.get_id() != "help")
            .map(clap::Arg::is_required_set)
            .collect();
        let acts = !own.is_empty() && own.iter().all(|required| !required);
        let lists = acts || command.find_subcommand("list").is_some();
        command = command
            .disable_help_subcommand(true)
            .arg_required_else_help(!lists);
        // A group with no argument of its own has its missing verb said by
        // the line, whatever flag it carries: clap's own refusal would fire
        // only beside a global flag. One that takes an argument (`hook
        // <ENGINE>`) keeps clap's.
        if own.is_empty() {
            command = command.subcommand_required(false);
        }
    }
    for name in names {
        command = command.mut_subcommand(name, without_help_command);
    }
    command
}
