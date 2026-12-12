//! Why a claim of an ask's name was refused.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ApprovalsRejection {
    /// Another ask holds the name.
    NameTaken { ask_id: String },
}

impl fmt::Display for ApprovalsRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for ApprovalsRejection {
    fn code(&self) -> &str {
        match self {
            ApprovalsRejection::NameTaken { .. } => code!("name-taken"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            ApprovalsRejection::NameTaken { ask_id } => vec![("ask_id", ask_id.as_str().into())],
        }
    }
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every rejection, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![Box::new(ApprovalsRejection::NameTaken {
        ask_id: "ask-tidy-wren".to_string(),
    })]
}
