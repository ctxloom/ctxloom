use std::fmt;

use coded_diagnostic::Diagnostic;

struct English<'a>(&'a dyn Diagnostic);

impl fmt::Display for English<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::catalog::render(runner_wire::EN_US.1, self.0, f)
    }
}

/// A diagnostic of `runner-wire` in words, for what an agent is told.
pub fn say(diagnostic: &dyn Diagnostic) -> String {
    English(diagnostic).to_string()
}
