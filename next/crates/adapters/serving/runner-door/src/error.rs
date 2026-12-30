use std::fmt;

use coded_diagnostic::{Arg, Diagnostic};

/// Why the runners' door could not be opened, written or stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunnerDoorError {
    CannotMint {
        ext_err_txt: String,
    },
    CannotServe {
        ext_err_txt: String,
    },
    CannotStop {
        ext_err_txt: String,
    },
    CannotMakeKey {
        ext_err_txt: String,
    },
    CannotWriteRecord {
        path: String,
        ext_err_txt: String,
    },
    /// A call of the projectors' service named a projector that the daemon does not have, or none.
    UnknownProjector {
        name: String,
    },
}

impl Diagnostic for RunnerDoorError {
    fn code(&self) -> &str {
        match self {
            Self::CannotMint { .. } => coded_diagnostic::code!("cannot-mint"),
            Self::CannotServe { .. } => coded_diagnostic::code!("cannot-serve"),
            Self::CannotStop { .. } => coded_diagnostic::code!("cannot-stop"),
            Self::CannotMakeKey { .. } => coded_diagnostic::code!("cannot-make-key"),
            Self::CannotWriteRecord { .. } => coded_diagnostic::code!("cannot-write-record"),
            Self::UnknownProjector { .. } => coded_diagnostic::code!("unknown-projector"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Self::CannotMint { ext_err_txt }
            | Self::CannotServe { ext_err_txt }
            | Self::CannotStop { ext_err_txt }
            | Self::CannotMakeKey { ext_err_txt } => {
                vec![("ext_err_txt", ext_err_txt.as_str().into())]
            }
            Self::UnknownProjector { name } => vec![("name", name.as_str().into())],
            Self::CannotWriteRecord { path, ext_err_txt } => vec![
                ("path", path.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
        }
    }
}

impl fmt::Display for RunnerDoorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for RunnerDoorError {}
