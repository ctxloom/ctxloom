use std::fmt;

use coded_diagnostic::{Arg, Diagnostic};

/// Why the door could not be opened, written or stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DoorGrpcError {
    CannotMint { ext_err_txt: String },
    CannotServe { ext_err_txt: String },
    CannotStop { ext_err_txt: String },
    CannotWriteRecord { path: String, ext_err_txt: String },
}

impl Diagnostic for DoorGrpcError {
    fn code(&self) -> &str {
        match self {
            Self::CannotMint { .. } => coded_diagnostic::code!("cannot-mint"),
            Self::CannotServe { .. } => coded_diagnostic::code!("cannot-serve"),
            Self::CannotStop { .. } => coded_diagnostic::code!("cannot-stop"),
            Self::CannotWriteRecord { .. } => coded_diagnostic::code!("cannot-write-record"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Self::CannotMint { ext_err_txt }
            | Self::CannotServe { ext_err_txt }
            | Self::CannotStop { ext_err_txt } => {
                vec![("ext_err_txt", ext_err_txt.as_str().into())]
            }
            Self::CannotWriteRecord { path, ext_err_txt } => vec![
                ("path", path.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
        }
    }
}

impl fmt::Display for DoorGrpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for DoorGrpcError {}

/// What is wrong with a call as it arrived: said to the client in the status, by code and args.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BadCall {
    MissingCallId,
    MissingField { field: &'static str },
    UnknownWay { value: i32 },
}

impl Diagnostic for BadCall {
    fn code(&self) -> &str {
        match self {
            Self::MissingCallId => coded_diagnostic::code!("missing-call-id"),
            Self::MissingField { .. } => coded_diagnostic::code!("missing-field"),
            Self::UnknownWay { .. } => coded_diagnostic::code!("unknown-way"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Self::MissingCallId => Vec::new(),
            Self::MissingField { field } => vec![("field", (*field).into())],
            Self::UnknownWay { value } => vec![("value", Arg::Int(i64::from(*value)))],
        }
    }
}

impl fmt::Display for BadCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl From<BadCall> for tonic::Status {
    fn from(bad: BadCall) -> Self {
        tonic::Status::invalid_argument(bad.to_string())
    }
}
