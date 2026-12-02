//! The launcher of a daemon given none: it starts nothing, and says so.

use run_ports::{LaunchFailure, Limits, RunnerLauncher, Running, TurnCommand};

/// A launcher that refuses every start: a daemon built without one hosts no
/// process (its scripted children, in a test, start none).
pub(crate) struct Unlaunched;

fn refused() -> LaunchFailure {
    LaunchFailure {
        deterministic: true,
        detail: "this daemon was given no launcher to start a process with".to_string(),
    }
}

impl RunnerLauncher for Unlaunched {
    fn launch(&self, _: &TurnCommand, _: &Limits) -> Result<Box<dyn Running>, LaunchFailure> {
        Err(refused())
    }

    fn launch_terminal(&self, _: &TurnCommand) -> Result<Box<dyn Running>, LaunchFailure> {
        Err(refused())
    }

    fn launch_piped(&self, _: &TurnCommand) -> Result<run_ports::PipedProcess, LaunchFailure> {
        Err(refused())
    }
}

#[cfg(test)]
#[path = "unlaunched.test.rs"]
mod tests;
