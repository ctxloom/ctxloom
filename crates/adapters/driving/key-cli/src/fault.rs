//! The faults of the command line itself.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CliFault {
    /// The runtime the command blocks on could not start.
    Runtime { ext_err_txt: String },
    /// The answer could not be written out.
    Output { ext_err_txt: String },
    /// The file named is relative and the directory it is relative to is not
    /// known.
    NoDirectory { file: String, ext_err_txt: String },
    /// A verb that destroys what the old key sealed, in the default build: shown, and refused.
    NotInThisBuild { verb: String },
}

impl fmt::Display for CliFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for CliFault {
    fn code(&self) -> &str {
        match self {
            CliFault::Runtime { .. } => code!("runtime"),
            CliFault::Output { .. } => code!("output"),
            CliFault::NoDirectory { .. } => code!("no-directory"),
            CliFault::NotInThisBuild { .. } => code!("not-in-this-build"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            CliFault::Runtime { ext_err_txt } | CliFault::Output { ext_err_txt } => {
                vec![("ext_err_txt", ext_err_txt.as_str().into())]
            }
            CliFault::NotInThisBuild { verb } => vec![("verb", verb.as_str().into())],
            CliFault::NoDirectory { file, ext_err_txt } => vec![
                ("file", file.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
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
        Box::new(CliFault::Runtime {
            ext_err_txt: "too many open files".to_string(),
        }),
        Box::new(CliFault::Output {
            ext_err_txt: "broken pipe".to_string(),
        }),
        Box::new(CliFault::NoDirectory {
            file: "key.out".to_string(),
            ext_err_txt: "no current directory".to_string(),
        }),
        Box::new(CliFault::NotInThisBuild {
            verb: "project key import --replace".to_string(),
        }),
    ]
}
