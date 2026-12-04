//! What a report-only removal ends with, said by every frontend that can
//! report a removal rather than apply it.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// What a report-only run ends with: the plan was not applied, and the exact
/// command that would apply it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct RemovedNothing {
    pub command: String,
}

impl fmt::Display for RemovedNothing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for RemovedNothing {
    fn code(&self) -> &str {
        code!("removed-nothing")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![("command", self.command.as_str().into())]
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn samples() -> Vec<Box<dyn Diagnostic>> {
    vec![Box::new(RemovedNothing {
        command: "ctxloom session remove --session amber-swift-owl --yes".to_string(),
    })]
}

#[cfg(test)]
#[path = "removed_nothing.test.rs"]
mod tests;
