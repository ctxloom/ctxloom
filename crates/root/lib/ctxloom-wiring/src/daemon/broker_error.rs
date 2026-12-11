//! Why the supervisor's broker (a pinned nats-server) is not up.

use coded_diagnostic::{code, Arg, Diagnostic};

/// Why the broker could not be kept up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrokerError {
    /// No nats-server beside the ctxloom executable.
    Missing { path: String },
    /// The nats-server beside it is not the version this build is pinned to.
    Version {
        path: String,
        found: String,
        expected: String,
    },
    /// It says the pinned version, and its bytes are not the pinned file's.
    Altered {
        path: String,
        found: String,
        expected: String,
    },
    /// It was started and did not answer JetStream within the bound.
    Unready { seconds: u64 },
    /// The supervisor stopped restarting it.
    GaveUp { why: String },
}

impl std::fmt::Display for BrokerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for BrokerError {}

impl Diagnostic for BrokerError {
    fn code(&self) -> &str {
        match self {
            BrokerError::Missing { .. } => code!("broker-missing"),
            BrokerError::Version { .. } => code!("broker-version"),
            BrokerError::Altered { .. } => code!("broker-altered"),
            BrokerError::Unready { .. } => code!("broker-unready"),
            BrokerError::GaveUp { .. } => code!("broker-gave-up"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            BrokerError::Missing { path } => vec![("path", path.as_str().into())],
            BrokerError::Version {
                path,
                found,
                expected,
            } => vec![
                ("path", path.as_str().into()),
                ("found", found.as_str().into()),
                ("expected", expected.as_str().into()),
            ],
            BrokerError::Altered {
                path,
                found,
                expected,
            } => vec![
                ("path", path.as_str().into()),
                ("found", found.as_str().into()),
                ("expected", expected.as_str().into()),
            ],
            BrokerError::Unready { seconds } => vec![("seconds", seconds.to_string().into())],
            BrokerError::GaveUp { why } => vec![("why", why.as_str().into())],
        }
    }
}

/// One value of each, for the catalog's test.
#[cfg(any(test, feature = "test-support"))]
pub fn samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(BrokerError::Missing {
            path: "/home/u/.local/lib/ctxloom/nats-server".to_string(),
        }),
        Box::new(BrokerError::Version {
            path: "/home/u/.local/lib/ctxloom/nats-server".to_string(),
            found: "v2.9.0".to_string(),
            expected: "v2.14.10".to_string(),
        }),
        Box::new(BrokerError::Altered {
            path: "/home/u/.local/lib/ctxloom/nats-server".to_string(),
            found: "aa".to_string(),
            expected: "bb".to_string(),
        }),
        Box::new(BrokerError::Unready { seconds: 20 }),
        Box::new(BrokerError::GaveUp {
            why: "5 crashes".to_string(),
        }),
    ]
}
