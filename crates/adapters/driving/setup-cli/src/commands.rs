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
    vec![doctor(), init()]
}

/// The verbs this adds to the `project` noun, which the program's wiring
/// assembles from every crate that has one.
pub fn project_verbs() -> Vec<Command> {
    vec![clean(), remint()]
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
        .after_help("Examples:\n  ctxloom project clean            # report what would be removed\n  ctxloom project clean --yes")
        .arg(
            Arg::new("yes")
                .short('y')
                .long("yes")
                .action(ArgAction::SetTrue)
                .help("apply exactly the plan this reports"),
        )
}

fn remint() -> Command {
    Command::new("remint")
        .about("Name this project anew: write a new harp into .ctxloom/project, starting it empty")
        .long_about(
            "A project is named by the harp in the committed .ctxloom/project, so every clone, \
             shallow clone and worktree of a repository is one project, and so is a fork, until \
             it is re-minted. This writes a new harp into the marker, for you to commit: the \
             project starts empty, and the old one's history stays under its old harp, which \
             every checkout that still carries the old marker keeps.\n\n\
             Prints the new project's resource name.",
        )
        .after_help("Examples:\n  ctxloom project remint     # in a fork, to stop sharing the origin's project")
}

fn doctor() -> Command {
    Command::new("doctor")
        .about("Run deterministic setup checks (deps, agents, credentials, hooks, gitignore, containers, engine wiring)")
        .after_help(
            "Examples:\n  ctxloom doctor                       # every check, and the first fix\n  ctxloom doctor --deps                # only what this machine needs\n  ctxloom doctor --check credentials   # one check\n  ctxloom doctor --strict              # a warning fails too",
        )
        .arg(flag(
            "deps",
            "check ONLY machine-capability dependencies (git and its identity), for use before a project is set up",
        ))
        .arg(
            Arg::new("check")
                .long("check")
                .value_name("CHECK")
                .value_parser(doctor_checks::NAMES)
                .help("report only this check (by its name in the report)"),
        )
        .arg(flag(
            "strict",
            "exit refused (48) on a warning too, not only on a failed check",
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
        .after_help("Examples:\n  ctxloom init\n  ctxloom init --remote owner/repo\n  ctxloom init --bare --engine claude-code\n  ctxloom init --dry-run\n  ctxloom init prompt")
        .arg(
            Arg::new("remote")
                .long("remote")
                .action(ArgAction::Append)
                .value_name("REPO")
                .help("Personal ctxloom repo to add as a trusted remote (owner/repo or URL); repeatable"),
        )
        .arg(
            Arg::new("engine")
                .long("engine")
                .value_name("ENGINE")
                .help("the engine the new project's default agent runs on (claude-code when none); a project that is there already keeps its own"),
        )
        .arg(flag(
            "no-pull",
            "skip the dependency pull init ends with; declared dependencies stay uninstalled until 'ctxloom deps pull' runs",
        ))
        .arg(flag(
            "dry-run",
            "say what init would create, and write nothing",
        ))
        .arg(flag(
            "bare",
            "a first init only scaffolds: no ctxloom-default remote, and no default profiles or agents",
        ))
        .arg(
            Arg::new("runtime")
                .long("runtime")
                .value_name("RUNTIME")
                .value_parser(isolation_api::runtime_words().to_vec())
                .help("where the default agents run, written into every agent a first init creates (asked at a terminal, Enter keeps host; off one, without it no agents are created). A container runtime is offered and accepted only where `ctxloom doctor --check container` passes; host is not isolated: the agent runs as you, with your files"),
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
