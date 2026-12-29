use std::fmt;

use coded_diagnostic::{Arg, Diagnostic};

/// What is wrong with a file of the data directory that is read: it names the file, the key and what the key may be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigError {
    /// The file could not be read.
    Unreadable { file: String, ext_err_txt: String },
    /// The file could not be written.
    Unwritable { file: String, ext_err_txt: String },
    /// The file is no JSON, or no object.
    NotJson { file: String, ext_err_txt: String },
    /// A key that the file may not have; `allowed` are the keys it may.
    BadKey {
        file: String,
        key: String,
        allowed: String,
    },
    /// A key with a value it may not have; `allowed` says what it may be.
    BadValue {
        file: String,
        key: String,
        allowed: String,
    },
    /// A key that the file must have.
    MissingKey {
        file: String,
        key: String,
        allowed: String,
    },
}

impl ConfigError {
    /// The file, the key (empty when the file as a whole is wrong), and what it may be, each as a word of its own.
    pub fn parts(&self) -> (&str, &str, Vec<String>) {
        let list = |text: &str| text.split(", ").map(str::to_owned).collect::<Vec<_>>();
        match self {
            Self::Unreadable { file, .. }
            | Self::Unwritable { file, .. }
            | Self::NotJson { file, .. } => (file, "", Vec::new()),
            Self::BadKey { file, key, allowed }
            | Self::BadValue { file, key, allowed }
            | Self::MissingKey { file, key, allowed } => (file, key, list(allowed)),
        }
    }
}

impl Diagnostic for ConfigError {
    fn code(&self) -> &str {
        match self {
            Self::Unreadable { .. } => coded_diagnostic::code!("unreadable"),
            Self::Unwritable { .. } => coded_diagnostic::code!("unwritable"),
            Self::NotJson { .. } => coded_diagnostic::code!("not-json"),
            Self::BadKey { .. } => coded_diagnostic::code!("bad-key"),
            Self::BadValue { .. } => coded_diagnostic::code!("bad-value"),
            Self::MissingKey { .. } => coded_diagnostic::code!("missing-key"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Self::Unreadable { file, ext_err_txt }
            | Self::Unwritable { file, ext_err_txt }
            | Self::NotJson { file, ext_err_txt } => vec![
                ("file", file.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
            Self::BadKey { file, key, allowed }
            | Self::BadValue { file, key, allowed }
            | Self::MissingKey { file, key, allowed } => vec![
                ("file", file.as_str().into()),
                ("key", key.as_str().into()),
                ("allowed", allowed.as_str().into()),
            ],
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for ConfigError {}
