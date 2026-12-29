//! The program's own switch that leaves a project's own settings out (AGENT-TRUST-001): until the person has trusted a project, a program
//! is started without what the project's files would have it run (servers, hooks, plugins, permissions, skills), by the program's own
//! switch. What the switch does not leave out (the person's own settings and plugins) stays.

use crate::TurnCommand;

/// How a program is started without a project's own settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectSwitch {
    /// Arguments that go before all others on the command line: the program's switch.
    pub args: Vec<String>,
    /// The project's files, relative to the project's folder (a folder ends in a slash), that the program reads by itself and that run
    /// something. `project trust` shows them and what they would run, and a start without trust says they are left out.
    pub leaves_out: Vec<String>,
}

impl ProjectSwitch {
    /// `command` with the switch before every other argument (a prompt that ends the line stays last).
    pub fn apply(&self, command: &mut TurnCommand) {
        command.args.splice(0..0, self.args.iter().cloned());
    }
}

#[cfg(test)]
#[path = "project_switch.test.rs"]
mod tests;
