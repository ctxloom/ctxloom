//! Why a runtime could not do what it was asked.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeError {
    /// The runtime's program could not be started.
    NotStarted {
        runtime: String,
        ext_err_txt: String,
    },
    /// An answer of the runtime was not what its program says (a missing field, a number that is none).
    Unexpected { runtime: String, what: String },
    /// The runtime refused what was asked of it; `last` are the last lines it said.
    Refused {
        runtime: String,
        asked: String,
        last: String,
    },
    /// The runtime did not end within the time given, and was ended.
    TimedOut { runtime: String, asked: String },
    /// A file that a build needs could not be written or read.
    Files { path: String, ext_err_txt: String },
    /// Something of the machine itself could not be had: its addresses, a service of the check's own, the claim on what is made.
    Machine { what: String, ext_err_txt: String },
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for RuntimeError {}

impl Diagnostic for RuntimeError {
    fn code(&self) -> &str {
        match self {
            RuntimeError::NotStarted { .. } => code!("not-started"),
            RuntimeError::Unexpected { .. } => code!("unexpected"),
            RuntimeError::Refused { .. } => code!("refused"),
            RuntimeError::TimedOut { .. } => code!("timed-out"),
            RuntimeError::Files { .. } => code!("files"),
            RuntimeError::Machine { .. } => code!("machine"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            RuntimeError::NotStarted {
                runtime,
                ext_err_txt,
            } => vec![
                ("runtime", runtime.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
            RuntimeError::Unexpected { runtime, what } => vec![
                ("runtime", runtime.as_str().into()),
                ("what", what.as_str().into()),
            ],
            RuntimeError::Refused {
                runtime,
                asked,
                last,
            } => vec![
                ("runtime", runtime.as_str().into()),
                ("asked", asked.as_str().into()),
                ("last", last.as_str().into()),
            ],
            RuntimeError::TimedOut { runtime, asked } => vec![
                ("runtime", runtime.as_str().into()),
                ("asked", asked.as_str().into()),
            ],
            RuntimeError::Files { path, ext_err_txt } => vec![
                ("path", path.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
            RuntimeError::Machine { what, ext_err_txt } => vec![
                ("what", what.as_str().into()),
                ("ext_err_txt", ext_err_txt.as_str().into()),
            ],
        }
    }
}

/// One value of every error, for the catalog test.
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(RuntimeError::NotStarted {
            runtime: "podman".into(),
            ext_err_txt: "permission denied".into(),
        }),
        Box::new(RuntimeError::Unexpected {
            runtime: "docker".into(),
            what: "the size of an image is no number".into(),
        }),
        Box::new(RuntimeError::Refused {
            runtime: "docker".into(),
            asked: "build the image".into(),
            last: "Error: short-name resolution enforced".into(),
        }),
        Box::new(RuntimeError::TimedOut {
            runtime: "podman".into(),
            asked: "build the image".into(),
        }),
        Box::new(RuntimeError::Files {
            path: "/tmp/ctxloom/Containerfile".into(),
            ext_err_txt: "no space left on device".into(),
        }),
        Box::new(RuntimeError::Machine {
            what: "list the addresses of the machine".into(),
            ext_err_txt: "permission denied".into(),
        }),
    ]
}

#[cfg(test)]
#[path = "error.test.rs"]
mod tests;
