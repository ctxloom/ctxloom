//! Why `ctxloom daemon stop` could not do what it was asked.

use coded_diagnostic::{code, Arg, Diagnostic};

/// Why a stop was refused or could not be asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StopError {
    /// The duration is no span.
    BadDuration { value: String, cause: String },
    /// A daemon holds the store but does not answer its health check (its
    /// loop is stalled): it cannot be asked to stop, and is never reported
    /// absent.
    Stalled { pid: u32, endpoint: String },
}

impl std::fmt::Display for StopError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for StopError {}

impl Diagnostic for StopError {
    fn code(&self) -> &str {
        match self {
            StopError::BadDuration { .. } => code!("daemon-bad-duration"),
            StopError::Stalled { .. } => code!("daemon-stalled"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            StopError::BadDuration { value, cause } => vec![
                ("value", value.as_str().into()),
                ("ext_err_txt", cause.as_str().into()),
            ],
            StopError::Stalled { pid, endpoint } => vec![
                ("pid", pid.to_string().into()),
                ("endpoint", endpoint.as_str().into()),
            ],
        }
    }
}

/// One value of each, for the catalog's test.
#[cfg(any(test, feature = "test-support"))]
pub fn samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(StopError::BadDuration {
            value: "soon".to_string(),
            cause: "not a span".to_string(),
        }),
        Box::new(StopError::Stalled {
            pid: 4242,
            endpoint: "https://127.0.0.1:4000".to_string(),
        }),
    ]
}
