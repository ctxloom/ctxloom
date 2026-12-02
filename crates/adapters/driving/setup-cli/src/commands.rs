//! The setup commands' shape: nouns, flags and arguments.

use clap::{Arg, ArgAction, Command};

fn flag(name: &'static str, help: &'static str) -> Arg {
    Arg::new(name)
        .long(name)
        .action(ArgAction::SetTrue)
        .help(help)
}

/// The nouns this adds to the command line.
pub fn nouns() -> Vec<Command> {
    vec![auth(), clean(), doctor(), init()]
}

fn auth() -> Command {
    Command::new("auth")
        .about("Show how engines authenticate and whether each credential is exported")
        .long_about(
            "Every agent ctxloom spawns uses one long-lived token you mint and export: for \
             claude, run 'claude setup-token' and export CLAUDE_CODE_OAUTH_TOKEN, or export it \
             from your secret manager.\n\n\
             ctxloom never collects, stores or mints a credential. It reads the token from the \
             environment it is launched in, so this reports whether each is exported and never \
             its value, and there is no command that takes one.",
        )
        .after_help("Examples:\n  ctxloom auth\n  ctxloom auth status")
        .subcommand(Command::new("status").about(
            "Show whether each engine's credential is present in the environment (never its value)",
        ))
}

fn clean() -> Command {
    Command::new("clean")
        .about("Remove this project's regenerable cache, keeping everything a clone cannot restore")
        .long_about(
            "Removes .ctxloom/cache: the pulled bundle copies, the git clone cache and the \
             assembled context files. Each is rebuilt by a command the report names.\n\n\
             Never taken: authored content and profiles, lock.yaml, a session's identity and \
             its output dir. Without --yes this only reports. \
             What it removes is kept in .ctxloom/state/trash for 7 days.",
        )
        .after_help("Examples:\n  ctxloom clean            # report what would be removed\n  ctxloom clean --yes")
        .arg(
            Arg::new("yes")
                .short('y')
                .long("yes")
                .action(ArgAction::SetTrue)
                .help("apply exactly the plan this reports"),
        )
}

fn doctor() -> Command {
    Command::new("doctor")
        .about("Run deterministic setup checks (deps, agents, hooks, MCP, gitignore)")
        .after_help(
            "Examples:\n  ctxloom doctor            # the warnings, and the first fix\n  ctxloom doctor --all      # every check\n  ctxloom doctor --deps     # only what this machine needs\n  ctxloom doctor --fix      # remove stale ctxloom hook entries, then report",
        )
        .arg(flag("all", "list every check in the text report, not only the warnings"))
        .arg(flag(
            "deps",
            "check ONLY machine-capability dependencies (git and its identity), for use before a project is set up",
        ))
        .arg(flag(
            "fix",
            "remove settings hook entries that run a 'ctxloom hook' subcommand this ctxloom does not have, then report",
        ))
}

/// The runtime words as a sentence: `a, b or c`.
fn runtime_phrase() -> String {
    match isolation_api::runtime_words() {
        [head @ .., last] => format!("{} or {last}", head.join(", ")),
        [] => String::new(),
    }
}

fn init() -> Command {
    Command::new("init")
        .about("Set up ctxloom in this project (or re-run it)")
        .long_about(format!(
            "A first init registers ctxloom-default (github.com/ctxloom/ctxloom-default) as a \
             trusted remote and makes default profiles and agents (one question at a \
             terminal asks where agents run: {runtimes}; \
             off a terminal pass --runtime, or no agents are made); --bare leaves all of \
             that out. At a terminal it asks to confirm the remote, then asks for more bundle repositories one at a time (owner/repo or URL, a \
             blank line to finish), each registered as --remote registers it. Off a terminal \
             nothing is asked: only the flags apply, and the output says no additional \
             repositories were asked for.",
            runtimes = runtime_phrase(),
        ))
        .after_help("Examples:\n  ctxloom init\n  ctxloom init --remote owner/repo\n  ctxloom init --bare\n  ctxloom init prompt")
        .arg(
            Arg::new("remote")
                .long("remote")
                .action(ArgAction::Append)
                .value_name("REPO")
                .help("Personal ctxloom repo to add as a trusted remote (owner/repo or URL); repeatable"),
        )
        .arg(flag(
            "bare",
            "a first init only scaffolds: no ctxloom-default remote, and no default profiles or agents",
        ))
        .arg(
            Arg::new("runtime")
                .long("runtime")
                .value_name("RUNTIME")
                .value_parser(isolation_api::runtime_words().to_vec())
                .help("where the default agents run, written into every agent a first init creates (asked at a terminal, Enter keeps host; off one, without it no agents are created). A container runtime is offered and accepted only where `ctxloom container check` passes; host is not isolated: the agent runs as you, with your files"),
        )
        .arg(
            Arg::new("forge")
                .long("forge")
                .value_name("FORGE")
                .help("Bind every --remote to this forge (github, git, or a configured forges: label)"),
        )
        .subcommand(
            Command::new("prompt")
                .about("Print ctxloom's setup prompt (companions, profiles, agents) for the LLM to follow"),
        )
}

#[cfg(test)]
#[path = "commands.test.rs"]
mod tests;
