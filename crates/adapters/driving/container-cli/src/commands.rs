//! The command's shape.

use clap::{Arg, ArgAction, Command};

/// The nouns this adds to the command line.
pub fn nouns() -> Vec<Command> {
    vec![container()]
}

fn engine() -> Arg {
    Arg::new("engine")
        .value_name("ENGINE")
        .help("The engine whose agent image this is about (the configured default when omitted)")
}

fn container_tool(help: &'static str) -> Arg {
    Arg::new("container-tool")
        .long("container-tool")
        .value_name("TOOL")
        .help(help)
}

fn container() -> Command {
    Command::new("container")
        .about("Manage agent container images")
        .long_about(
            "Manage the per-engine agent images a containerized engine runs in \
             (agents with a container runtime, or a project 'runtime:' default that is one; `ctxloom agent create --help` lists the runtime words).",
        )
        .subcommand(check())
        .subcommand(build())
        .subcommand(prune())
        .subcommand(scaffold())
        .subcommand(tooling())
}

fn check() -> Command {
    Command::new("check")
        .about("Diagnose container capability (container tool, image, shared filesystem)")
        .long_about(
            "Report whether containerized agents (those with a container runtime) can \
             launch here: whether THIS process runs inside a \
             container, which container tool is reachable, whether the engine's agent image \
             is present locally, and whether the tool's daemon shares this filesystem.\n\n\
             Diagnostic only: no probe outcome fails the command, and nothing is built or \
             changed - read the report, not the exit code. A usage error is still an error \
             (an unknown engine argument, or a --format this build cannot render).",
        )
        .after_help("Examples:\n  ctxloom container check")
        .arg(engine())
}

fn build() -> Command {
    Command::new("build")
        .about("Build the agent container image for an engine")
        .long_about(
            "Build the agent image a containerized run of the given engine uses (the \
             configured default engine when omitted). The engine is validated before any \
             daemon is touched.",
        )
        .after_help(
            "Examples:\n  ctxloom container build\n  ctxloom container build --container-tool podman",
        )
        .arg(engine())
        .arg(container_tool(
            "container tool to build with (docker|podman); auto-detected when empty",
        ))
}

fn prune() -> Command {
    Command::new("prune")
        .about("Remove superseded ctxloom agent images (a dry run unless --yes)")
        .long_about(
            "Find the agent images ctxloom built that nothing uses any more, and - with --yes - \
             remove them. Without --yes this only prints the plan. Available in both builds of \
             ctxloom: images are caches, never recorded history, and prune touches nothing else.\n\n\
             Exit status: 0 when the plan printed or everything planned was removed; 32 when any \
             removal failed; 48 when no container tool is available.",
        )
        .after_help(
            "Examples:\n  ctxloom container prune\n  ctxloom container prune --yes --min-age 72h",
        )
        .arg(
            Arg::new("yes")
                .short('y')
                .long("yes")
                .action(ArgAction::SetTrue)
                .help("remove the superseded images (default: print the plan and remove nothing)"),
        )
        .arg(
            Arg::new("min-age")
                .long("min-age")
                .value_name("DURATION")
                .help("keep any image younger than this (a duration such as 72h)"),
        )
        .arg(container_tool(
            "sweep this container tool (docker|podman); the first available one when empty",
        ))
}

fn scaffold() -> Command {
    Command::new("scaffold")
        .about("Write a project devcontainer seeded from ctxloom's default base")
        .long_about(
            "Write .devcontainer/devcontainer.json and a .devcontainer/Dockerfile seeded from \
             ctxloom's embedded default base, so the agent image's base is a file you can edit.\n\n\
             Refused when the project already has a devcontainer (.devcontainer/ or \
             .devcontainer.json): edit that one instead.",
        )
        .after_help("Examples:\n  ctxloom container scaffold")
}

fn tooling() -> Command {
    Command::new("tooling")
        .about("Agent-image tooling declarations from registered companions")
        .long_about(
            "Collect every registered companion's typed 'tooling' declaration - the tools its \
             content needs inside the agent container image - and emit them with instructions \
             for the LLM. Only companions you registered ('ctxloom companion add') contribute; \
             nothing is ever applied automatically.",
        )
        .subcommand(
            Command::new("list")
                .about("Emit registered companions' agent-image tooling declarations for the LLM to apply")
                .after_help("Examples:\n  ctxloom container tooling list"),
        )
}
