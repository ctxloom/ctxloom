//! The ONE module of this crate that spawns a process (containment gate G10):
//! a command line goes through here or it does not run.

use std::path::Path;
use std::time::Duration;

use process_env::EnvSnapshot;

use crate::spec::RenderedArgv;
use run_within::{run_within, Spec, Within};

/// Run `bin args` in `env`, bounded: whether it exited 0 within `answer_within`.
/// A program that never answers is killed with everything it started, not
/// waited on; `drain_grace` is how long an answered one's output is waited for.
pub(crate) fn answers(
    bin: &Path,
    args: &[&str],
    env: &EnvSnapshot,
    answer_within: Duration,
    drain_grace: Duration,
) -> bool {
    let spec = Spec::new(bin).args(args).envs(env.vars());
    let within = Within::new(answer_within).drain_grace(drain_grace);
    run_within(&spec, &within)
        .ok()
        .and_then(|outcome| outcome.status)
        .is_some_and(|status| status.success())
}

/// The engine commands that are not a container's `create`: each form has its
/// own variant, so no caller writes engine flags of its own.
pub(crate) enum EngineCommand<'a> {
    ImageInspect(&'a str),
    Build {
        tag: &'a str,
        base_arg: Option<&'a str>,
        file: &'a Path,
        context: &'a Path,
    },
    Tag {
        from: &'a str,
        to: &'a str,
    },
    /// The `ctxloom-agent-*` images, one `repository:tag` per line, those
    /// older than `until` when given.
    AgentImages {
        until: Option<&'a str>,
    },
    ImageRemove(&'a str),
    /// A container's `create`, as a spec rendered it.
    Create(&'a RenderedArgv),
    /// Start the container `0` and wait for it, its output attached.
    Start(&'a str),
    /// Remove the container `0`, running or not.
    ContainerRemove(&'a str),
    /// The ids of the containers of `run` under ctxloom home `home`, running
    /// or not, found by the labels the spec puts on them.
    ContainersOf {
        run: &'a str,
        home: &'a str,
    },
    /// Remove the containers `0`, running or not.
    ContainersRemove(&'a [&'a str]),
}

impl EngineCommand<'_> {
    fn args(&self) -> Vec<String> {
        let words = |list: &[&str]| list.iter().map(ToString::to_string).collect::<Vec<_>>();
        match self {
            EngineCommand::ImageInspect(image) => words(&["image", "inspect", image]),
            EngineCommand::Build {
                tag,
                base_arg,
                file,
                context,
            } => {
                let mut args = words(&["build", "-t", tag]);
                if let Some(base) = base_arg {
                    args.extend(words(&["--build-arg", &format!("BASE_IMAGE={base}")]));
                }
                args.extend(words(&["-f", &file.display().to_string()]));
                args.push(context.display().to_string());
                args
            }
            EngineCommand::Tag { from, to } => words(&["tag", from, to]),
            EngineCommand::AgentImages { until } => {
                let mut args = words(&[
                    "images",
                    "--format",
                    "{{.Repository}}:{{.Tag}}",
                    "--filter",
                    "reference=ctxloom-agent-*",
                ]);
                if let Some(until) = until {
                    args.extend(words(&["--filter", &format!("until={until}")]));
                }
                args
            }
            EngineCommand::ImageRemove(image) => words(&["image", "rm", image]),
            EngineCommand::Create(argv) => argv.as_slice().to_vec(),
            EngineCommand::Start(name) => words(&["start", "-a", name]),
            EngineCommand::ContainerRemove(name) => words(&["rm", "-f", name]),
            EngineCommand::ContainersOf { run, home } => words(&[
                "ps",
                "-a",
                "-q",
                "--filter",
                &format!("label=ctxloom.run={run}"),
                "--filter",
                &format!("label=ctxloom.home={home}"),
            ]),
            EngineCommand::ContainersRemove(ids) => {
                let mut args = words(&["rm", "-f"]);
                args.extend(ids.iter().map(ToString::to_string));
                args
            }
        }
    }
}

/// What a finished engine command left.
#[derive(Debug)]
pub(crate) struct Ran {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Why an engine command left nothing to read: it was never started, or it
/// was killed for running out of time. Neither says the runtime is absent.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Unrun {
    /// The program could not be started; the OS's own words.
    Spawn(String),
    /// It ran past its deadline and was killed with what it started.
    TimedOut,
}

/// Run `command` under `bin` in `env`, bounded by `deadline`, saying why when
/// it left no outcome.
pub(crate) fn run_reporting(
    bin: &Path,
    command: &EngineCommand,
    env: &EnvSnapshot,
    deadline: Duration,
    drain_grace: Duration,
) -> Result<Ran, Unrun> {
    let spec = Spec::new(bin).args(command.args()).envs(env.vars());
    let within = Within::new(deadline).drain_grace(drain_grace);
    let outcome = run_within(&spec, &within).map_err(|e| Unrun::Spawn(e.to_string()))?;
    let status = outcome.status.ok_or(Unrun::TimedOut)?;
    Ok(Ran {
        success: status.success(),
        stdout: String::from_utf8_lossy(&outcome.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&outcome.stderr).into_owned(),
    })
}

/// Run `command` under `bin` in `env`, bounded by `deadline`: `None` when it
/// could not be run or ran out of time.
pub(crate) fn run(
    bin: &Path,
    command: &EngineCommand,
    env: &EnvSnapshot,
    deadline: Duration,
    drain_grace: Duration,
) -> Option<Ran> {
    run_reporting(bin, command, env, deadline, drain_grace).ok()
}

#[cfg(test)]
#[path = "exec.test.rs"]
mod tests;
