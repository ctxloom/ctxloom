//! The program's own switch that leaves a project's own settings out (AGENT-TRUST-001): until the person has trusted a project, a program
//! is started without what the project's files would have it run (servers, hooks, plugins, permissions, skills), by the program's own
//! switch. What the switch does not leave out (the person's own settings and plugins) stays.

use std::fmt;

use coded_diagnostic::{Arg, Diagnostic};

use crate::{Engine, TurnCommand};

/// How a program is started without a project's own settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectSwitch {
    /// Arguments that go before all others on the command line: the program's switch.
    pub args: Vec<String>,
    /// The project's files, relative to the project's folder (a folder ends in a slash), that the program reads by itself and that run
    /// something. `project trust` shows them and what they would run, and a start without trust says they are left out.
    pub leaves_out: Vec<String>,
    /// Folders below those of `leaves_out` (each ends in a slash) where the program keeps whole checkouts of other projects: no program file
    /// of this project, since the program loads nothing from there for an agent that works outside them. An agent that works IN one has
    /// that folder looked at as its own place. Every other folder below `leaves_out` is read, also those that are not known.
    pub holds_checkouts: Vec<String>,
}

impl ProjectSwitch {
    /// `command` with the switch before every other argument (a prompt that ends the line stays last).
    pub fn apply(&self, command: &mut TurnCommand) {
        command.args.splice(0..0, self.args.iter().cloned());
    }
}

/// A program with no switch, in a project that is not trusted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoProjectSwitch {
    pub engine: String,
}

impl fmt::Display for NoProjectSwitch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for NoProjectSwitch {
    fn code(&self) -> &str {
        run_ports_code!("no-project-switch")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![("engine", self.engine.as_str().into())]
    }
}

impl ProjectSwitch {
    /// What a start needs of the program's switch: nothing in a trusted project; else the program's switch, or a refusal naming the
    /// program where it has none (the tenet is to refuse rather than weaken).
    pub fn needed(
        engine: &dyn Engine,
        trusted: bool,
    ) -> Result<Option<ProjectSwitch>, NoProjectSwitch> {
        match (trusted, engine.without_project_settings()) {
            (true, _) => Ok(None),
            (false, Some(switch)) => Ok(Some(switch)),
            (false, None) => Err(NoProjectSwitch {
                engine: engine.name().to_owned(),
            }),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![Box::new(NoProjectSwitch {
        engine: "opencode".to_owned(),
    })]
}

#[cfg(test)]
#[path = "project_switch.test.rs"]
mod tests;
