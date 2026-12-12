//! Why a station's link to the daemon failed.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum StationError {
    /// The daemon admits no station yet (the gate's holder admission is S7's).
    Unadmitted,
    /// The daemon refused the attach, for `reason`.
    AttachRefused { reason: String },
    /// The renewal for `epoch` was refused: a later attachment holds the site.
    Superseded { epoch: u32 },
    /// The endpoint file could not be published, for `reason`.
    EndpointUnpublished { reason: String },
    /// No renewal got through for `seconds`, past the attachment's time.
    Lost { seconds: u64 },
}

impl fmt::Display for StationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for StationError {
    fn code(&self) -> &str {
        match self {
            StationError::Unadmitted => code!("unadmitted"),
            StationError::AttachRefused { .. } => code!("attach-refused"),
            StationError::Superseded { .. } => code!("superseded"),
            StationError::EndpointUnpublished { .. } => code!("endpoint-unpublished"),
            StationError::Lost { .. } => code!("lost"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            StationError::Unadmitted => Vec::new(),
            StationError::AttachRefused { reason }
            | StationError::EndpointUnpublished { reason } => {
                vec![("reason", reason.as_str().into())]
            }
            StationError::Superseded { epoch } => vec![("epoch", Arg::Uint(u64::from(*epoch)))],
            StationError::Lost { seconds } => vec![("seconds", Arg::Uint(*seconds))],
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
    vec![
        Box::new(StationError::Unadmitted),
        Box::new(StationError::AttachRefused {
            reason: "its bootstrap was spent".to_string(),
        }),
        Box::new(StationError::Superseded { epoch: 1 }),
        Box::new(StationError::EndpointUnpublished {
            reason: "no such directory".to_string(),
        }),
        Box::new(StationError::Lost { seconds: 31 }),
    ]
}
