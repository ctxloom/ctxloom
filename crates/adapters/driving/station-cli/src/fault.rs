//! The faults of the command line itself.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CliFault {
    /// The bare noun prints help, and help is prose: no encoding carries it.
    HelpNotPayload { format: String },
    /// The answer could not be written out.
    Output { ext_err_txt: String },
    /// The daemon answered UNIMPLEMENTED for `method`: it is older than this
    /// command.
    DaemonOlder { method: String },
}

impl fmt::Display for CliFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for CliFault {
    fn code(&self) -> &str {
        match self {
            CliFault::HelpNotPayload { .. } => code!("help-not-payload"),
            CliFault::Output { .. } => code!("output"),
            CliFault::DaemonOlder { .. } => code!("daemon-older"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            CliFault::HelpNotPayload { format } => vec![("format", format.as_str().into())],
            CliFault::Output { ext_err_txt } => vec![("ext_err_txt", ext_err_txt.as_str().into())],
            CliFault::DaemonOlder { method } => vec![("method", method.as_str().into())],
        }
    }
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every fault, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(CliFault::HelpNotPayload {
            format: "json".to_string(),
        }),
        Box::new(CliFault::Output {
            ext_err_txt: "broken pipe".to_string(),
        }),
        Box::new(CliFault::DaemonOlder {
            method: "GetSiteStatus".to_string(),
        }),
    ]
}
