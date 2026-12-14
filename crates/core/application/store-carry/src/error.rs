//! Why a record could not be retyped.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// A record of an old shape that the rewrite cannot carry.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum RewriteError {
    /// An enum the old shape wrote by name, whose name no build of ctxloom has known: the number
    /// the frozen type holds cannot be told.
    UnknownEnum {
        message: String,
        field: String,
        name: String,
    },
}

impl fmt::Display for RewriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for RewriteError {}

impl Diagnostic for RewriteError {
    fn code(&self) -> &str {
        match self {
            RewriteError::UnknownEnum { .. } => code!("unknown-enum"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            RewriteError::UnknownEnum {
                message,
                field,
                name,
            } => vec![
                ("message", message.as_str().into()),
                ("field", field.as_str().into()),
                ("name", name.as_str().into()),
            ],
        }
    }
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![Box::new(RewriteError::UnknownEnum {
        message: "ctxloom.sessions.v1.MessageSent".to_string(),
        field: "delivery".to_string(),
        name: "DELIVERY_UNHEARD_OF".to_string(),
    })]
}
