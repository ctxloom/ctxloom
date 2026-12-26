use std::fmt;

use coded_diagnostic::{Arg, Diagnostic};

/// Why the bus is not up. None of them holds the key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BusError {
    /// No `nats-server` where it should be.
    BinaryMissing { path: String },
    /// There is a file, and it cannot be run, or is not a `nats-server`.
    BinaryUnusable { path: String, ext_err_txt: String },
    /// The key file can be read by others than its owner.
    KeyExposed { path: String, mode: String },
    /// The key file cannot be read, is not a key, or cannot be made.
    KeyUnusable { path: String, ext_err_txt: String },
    /// The directory, config or record of the bus.
    Files { what: String, ext_err_txt: String },
}

impl Diagnostic for BusError {
    fn code(&self) -> &str {
        match self {
            BusError::BinaryMissing { .. } => coded_diagnostic::code!("binary-missing"),
            BusError::BinaryUnusable { .. } => coded_diagnostic::code!("binary-unusable"),
            BusError::KeyExposed { .. } => coded_diagnostic::code!("key-exposed"),
            BusError::KeyUnusable { .. } => coded_diagnostic::code!("key-unusable"),
            BusError::Files { .. } => coded_diagnostic::code!("files"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            BusError::BinaryMissing { path } => vec![("path", path.as_str().into())],
            BusError::BinaryUnusable { path, ext_err_txt }
            | BusError::KeyUnusable { path, ext_err_txt } => vec![
                ("path", path.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
            BusError::KeyExposed { path, mode } => vec![
                ("path", path.as_str().into()),
                ("mode", mode.as_str().into()),
            ],
            BusError::Files { what, ext_err_txt } => vec![
                ("what", what.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
        }
    }
}

impl fmt::Display for BusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for BusError {}
