//! Why a config file could not be read. A third party's text (the OS's) is
//! the arg `ext_err_txt`, verbatim.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// This crate's en-US messages (`locales/en-US/messages.ftl`, ids under the
/// crate's name).
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ConfigFileError {
    /// A config file that is there and could not be read.
    Read { path: String, detail: String },
    /// A config file that is not UTF-8.
    NotText { path: String },
    /// A config file that could not be written.
    Write { path: String, detail: String },
    /// A secret file that is there and could not be read. `detail` is the
    /// OS's, never the file's.
    SecretFileRead { path: String, detail: String },
    /// A secret file that is not UTF-8.
    SecretFileNotText { path: String },
    /// A secret file over the size a secret is.
    SecretFileTooLarge { path: String },
    /// A secret file's path that is neither absolute nor under `~/`.
    SecretFileNotAbsolute { path: String },
    /// A secret file under `~/` with no user home to resolve it against.
    SecretFileNoHome { path: String },
    /// The home still holds its library's files at its root (`path` is the
    /// first found), where the library directory `library` is not yet: the
    /// layout moved (D-layout), and `ctxloom library migrate` moves the files.
    HomeNotMigrated { path: String, library: String },
}

impl fmt::Display for ConfigFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for ConfigFileError {}

impl Diagnostic for ConfigFileError {
    fn code(&self) -> &str {
        match self {
            ConfigFileError::Read { .. } => code!("read"),
            ConfigFileError::NotText { .. } => code!("not-text"),
            ConfigFileError::Write { .. } => code!("write"),
            ConfigFileError::SecretFileRead { .. } => code!("secret-file-read"),
            ConfigFileError::SecretFileNotText { .. } => code!("secret-file-not-text"),
            ConfigFileError::SecretFileTooLarge { .. } => code!("secret-file-too-large"),
            ConfigFileError::SecretFileNotAbsolute { .. } => code!("secret-file-not-absolute"),
            ConfigFileError::SecretFileNoHome { .. } => code!("secret-file-no-home"),
            ConfigFileError::HomeNotMigrated { .. } => code!("home-not-migrated"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            ConfigFileError::Read { path, detail }
            | ConfigFileError::Write { path, detail }
            | ConfigFileError::SecretFileRead { path, detail } => {
                vec![
                    ("path", path.as_str().into()),
                    ("ext_err_txt", detail.as_str().into()),
                ]
            }
            ConfigFileError::NotText { path }
            | ConfigFileError::SecretFileNotText { path }
            | ConfigFileError::SecretFileTooLarge { path }
            | ConfigFileError::SecretFileNotAbsolute { path }
            | ConfigFileError::SecretFileNoHome { path } => vec![("path", path.as_str().into())],
            ConfigFileError::HomeNotMigrated { path, library } => vec![
                ("path", path.as_str().into()),
                ("library", library.as_str().into()),
            ],
        }
    }
}

/// One value of every error here, for a catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(ConfigFileError::Read {
            path: "/p/.ctxloom/config.yaml".to_string(),
            detail: "permission denied".to_string(),
        }),
        Box::new(ConfigFileError::NotText {
            path: "/p/.ctxloom/config.yaml".to_string(),
        }),
        Box::new(ConfigFileError::Write {
            path: "/p/.ctxloom/config.yaml".to_string(),
            detail: "permission denied".to_string(),
        }),
        Box::new(ConfigFileError::SecretFileRead {
            path: "/run/secrets/token".to_string(),
            detail: "permission denied".to_string(),
        }),
        Box::new(ConfigFileError::SecretFileNotText {
            path: "/run/secrets/token".to_string(),
        }),
        Box::new(ConfigFileError::SecretFileTooLarge {
            path: "/run/secrets/token".to_string(),
        }),
        Box::new(ConfigFileError::SecretFileNotAbsolute {
            path: "token".to_string(),
        }),
        Box::new(ConfigFileError::SecretFileNoHome {
            path: "~/token".to_string(),
        }),
        Box::new(ConfigFileError::HomeNotMigrated {
            path: "/home/u/.ctxloom/config.yaml".to_string(),
            library: "/home/u/.ctxloom/library".to_string(),
        }),
    ]
}
