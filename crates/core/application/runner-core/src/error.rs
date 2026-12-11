//! Why the runner refused something.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunnerError {
    /// The agent called a tool its grant does not hold.
    ToolNotGranted { tool: String },
    /// A message of a turn was not fed: an earlier message of the same turn,
    /// `refused`, was refused by the engine and has not been taken since.
    FeedBehindRefused { refused: String },
    /// A message was not fed: the order to feed it cites no recorded page,
    /// which is the only right a runner has to feed its engine.
    FeedUncited { message: String },
    /// The outage's warning was not given: no token for it is held, the one
    /// input recorded after it is given (design D12 (ii)).
    WarningUntokened,
    /// A message was not fed: no engine is running to take it.
    NoEngine { message: String },
}

impl fmt::Display for RunnerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for RunnerError {}

impl Diagnostic for RunnerError {
    fn code(&self) -> &str {
        match self {
            RunnerError::ToolNotGranted { .. } => code!("tool-not-granted"),
            RunnerError::FeedBehindRefused { .. } => code!("feed-behind-refused"),
            RunnerError::FeedUncited { .. } => code!("feed-uncited"),
            RunnerError::WarningUntokened => code!("warning-untokened"),
            RunnerError::NoEngine { .. } => code!("no-engine"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            RunnerError::ToolNotGranted { tool } => vec![("tool", tool.as_str().into())],
            RunnerError::FeedBehindRefused { refused } => {
                vec![("refused", refused.as_str().into())]
            }
            RunnerError::FeedUncited { message } | RunnerError::NoEngine { message } => {
                vec![("message", message.as_str().into())]
            }
            RunnerError::WarningUntokened => Vec::new(),
        }
    }
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every error that is this crate's own, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(RunnerError::ToolNotGranted {
            tool: "launch_child".to_string(),
        }),
        Box::new(RunnerError::FeedBehindRefused {
            refused: "m2".to_string(),
        }),
        Box::new(RunnerError::FeedUncited {
            message: "m3".to_string(),
        }),
        Box::new(RunnerError::WarningUntokened),
        Box::new(RunnerError::NoEngine {
            message: "m4".to_string(),
        }),
    ]
}

#[cfg(test)]
#[path = "error.test.rs"]
mod tests;
