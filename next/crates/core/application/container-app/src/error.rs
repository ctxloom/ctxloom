//! What these commands fail with that no port or rule says already.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// What reaches the person, whoever made it.
pub type Failure = Box<dyn Diagnostic>;

/// A diagnostic of any crate, as a failure.
pub fn boxed(d: impl Diagnostic + 'static) -> Failure {
    Box::new(d)
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppError {
    /// The runtime that was asked for is not one of those that are installed.
    RuntimeNotInstalled { runtime: String },
    /// The agent's program does not run in the image that was built for it: the image is too old for it, or lacks what it needs.
    ProgramDoesNotRun {
        program: String,
        image: String,
        why: String,
    },
    /// There is no image of ctxloom's to make the box of the check from.
    NoImage { runtime: String },
    /// The proxy's box did not say that it was ready: `last` is the last of what it said.
    WayDidNotStart { proxy: String, last: String },
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for AppError {}

impl Diagnostic for AppError {
    fn code(&self) -> &str {
        match self {
            AppError::RuntimeNotInstalled { .. } => code!("runtime-not-installed"),
            AppError::ProgramDoesNotRun { .. } => code!("program-does-not-run"),
            AppError::NoImage { .. } => code!("no-image"),
            AppError::WayDidNotStart { .. } => code!("way-did-not-start"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            AppError::RuntimeNotInstalled { runtime } | AppError::NoImage { runtime } => {
                vec![("runtime", runtime.as_str().into())]
            }
            AppError::ProgramDoesNotRun {
                program,
                image,
                why,
            } => vec![
                ("program", program.as_str().into()),
                ("image", image.as_str().into()),
                ("why", why.as_str().into()),
            ],
            AppError::WayDidNotStart { proxy, last } => vec![
                ("proxy", proxy.as_str().into()),
                ("last", last.as_str().into()),
            ],
        }
    }
}

/// One value of every error, for the catalog test.
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(AppError::RuntimeNotInstalled {
            runtime: "docker".into(),
        }),
        Box::new(AppError::ProgramDoesNotRun {
            program: "claude-code".into(),
            image: "ctxloom-next-claude-code:own".into(),
            why: "claude: error while loading shared libraries: libc.so.6".into(),
        }),
        Box::new(AppError::NoImage {
            runtime: "podman".into(),
        }),
        Box::new(AppError::WayDidNotStart {
            proxy: "smokescreen".into(),
            last: "bind: cannot assign requested address".into(),
        }),
    ]
}

#[cfg(test)]
#[path = "error.test.rs"]
mod tests;
