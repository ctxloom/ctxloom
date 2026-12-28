use std::fmt;
use std::time::Duration;

use coded_diagnostic::{code, Arg, Diagnostic};

use crate::Refusal;

/// Why a request did not come to an answer that can be used. Every variant but the refusal is the asker's to repeat
/// under the same call id, which the daemon recognises.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskError {
    /// Nobody serves the subject: the daemon is away. Said at once, not after the wait.
    DaemonAway,
    /// Somebody was there and the answer did not come in time. A late answer is dropped.
    NoAnswer { within: Duration },
    /// The daemon said no, in its own typed words.
    Refused(Refusal),
    /// The request is larger than one message of the bus can be, and a request is not sent in chunks.
    TooLarge { size: u64, limit: u64 },
    /// Bytes that are no answer of this protocol, or an answer that is not the kind that was asked for.
    Garbled { why: String },
    /// The connection could not take the request.
    Connection { why: String },
}

impl AskError {
    /// One value of each, for the catalog test.
    #[cfg(any(test, feature = "test-support"))]
    pub fn samples() -> Vec<AskError> {
        vec![
            Self::DaemonAway,
            Self::NoAnswer {
                within: Duration::from_secs(30),
            },
            Self::Refused(Refusal::NoSuchWorker {
                worker: "brave-otter".into(),
            }),
            Self::TooLarge {
                size: 2_097_152,
                limit: 1_048_576,
            },
            Self::Garbled {
                why: "the answer is not a message".into(),
            },
            Self::Connection {
                why: "the connection is closed".into(),
            },
        ]
    }
}

impl Diagnostic for AskError {
    fn code(&self) -> &str {
        match self {
            Self::DaemonAway => code!("daemon-away"),
            Self::NoAnswer { .. } => code!("no-answer"),
            Self::Refused(refusal) => refusal.code(),
            Self::TooLarge { .. } => code!("too-large"),
            Self::Garbled { .. } => code!("garbled"),
            Self::Connection { .. } => code!("connection"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Self::DaemonAway => Vec::new(),
            Self::NoAnswer { within } => vec![("seconds", Arg::Uint(within.as_secs()))],
            Self::Refused(refusal) => refusal.args(),
            Self::TooLarge { size, limit } => {
                vec![("size", Arg::Uint(*size)), ("limit", Arg::Uint(*limit))]
            }
            Self::Garbled { why } | Self::Connection { why } => vec![("why", why.as_str().into())],
        }
    }
}

impl fmt::Display for AskError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}
impl std::error::Error for AskError {}

impl From<Refusal> for AskError {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}
