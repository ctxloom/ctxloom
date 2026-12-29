//! What can stop a change of the library, each with a code and its en-US text in `locales/en-US/messages.ftl`.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// Why a change was not made, or not made whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangeError {
    /// A file of the change is not as the command read it: somebody changed it meanwhile. Nothing was written.
    Stale { path: String },
    /// Something is where the change would put a new file or directory. Nothing was written.
    Exists { path: String },
    /// Something is gone that the change would take away or move. Nothing was written.
    Missing { path: String },
    /// The command's plan is more than one change to one tree, which no command of this program makes; nothing was written.
    MoreThanOne { paths: Vec<String> },
    /// A file operation failed; `why` is what the file layer said. The change is whole or not made: what a kill leaves is made good at
    /// the next use.
    Failed { path: String, why: String },
    /// The folder has no library to change.
    NoLibrary { folder: String },
    /// The use case refused it, in its own words.
    Refused { why: String },
    /// A bundle named for a companion: the name is kept for them, and nothing was written.
    KeptName { name: String },
    /// A bundle that ctxloom brings, which cannot be changed: a copy of it in the project can.
    BuiltIn { name: String },
    /// A removal that was not told to go ahead: what would go is listed, and nothing went.
    NotConfirmed { what: String, apply: String },
}

impl Diagnostic for ChangeError {
    fn code(&self) -> &str {
        match self {
            Self::Stale { .. } => code!("change-stale"),
            Self::Exists { .. } => code!("change-exists"),
            Self::Missing { .. } => code!("change-missing"),
            Self::MoreThanOne { .. } => code!("change-more-than-one"),
            Self::Failed { .. } => code!("change-failed"),
            Self::NoLibrary { .. } => code!("change-no-library"),
            Self::Refused { .. } => code!("change-refused"),
            Self::NotConfirmed { .. } => code!("change-not-confirmed"),
            Self::KeptName { .. } => code!("change-kept-name"),
            Self::BuiltIn { .. } => code!("change-built-in"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Self::Stale { path } | Self::Exists { path } | Self::Missing { path } => {
                vec![("path", path.as_str().into())]
            }
            Self::MoreThanOne { paths } => vec![("paths", paths.join(", ").into())],
            Self::Failed { path, why } => {
                vec![("path", path.as_str().into()), ("why", why.as_str().into())]
            }
            Self::NoLibrary { folder } => vec![("folder", folder.as_str().into())],
            Self::Refused { why } => vec![("why", why.as_str().into())],
            Self::KeptName { name } | Self::BuiltIn { name } => {
                vec![("name", name.as_str().into())]
            }
            Self::NotConfirmed { what, apply } => vec![
                ("what", what.as_str().into()),
                ("apply", apply.as_str().into()),
            ],
        }
    }
}

impl fmt::Display for ChangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for ChangeError {}

/// One value of every error, for the catalog test.
#[cfg(test)]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let some = |s: &str| s.to_string();
    vec![
        Box::new(ChangeError::Stale {
            path: some("content/bundles/v2/house/fragments/rules.md"),
        }),
        Box::new(ChangeError::Exists {
            path: some("content/bundles/v2/house"),
        }),
        Box::new(ChangeError::Missing {
            path: some("content/bundles/v2/house/fragments/rules.md"),
        }),
        Box::new(ChangeError::MoreThanOne {
            paths: vec![some("a.md"), some("b.md")],
        }),
        Box::new(ChangeError::Failed {
            path: some("config.yaml"),
            why: some("permission denied"),
        }),
        Box::new(ChangeError::NoLibrary {
            folder: some("/work"),
        }),
        Box::new(ChangeError::Refused {
            why: some("no such profile"),
        }),
        Box::new(ChangeError::BuiltIn {
            name: some("ctxloom"),
        }),
        Box::new(ChangeError::KeptName {
            name: some("bin-companion-acme"),
        }),
        Box::new(ChangeError::NotConfirmed {
            what: some("bundle house"),
            apply: some("ctxloom-next bundle remove house --yes"),
        }),
    ]
}
