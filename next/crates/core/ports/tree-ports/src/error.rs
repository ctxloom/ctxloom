//! Why a tree could not be made or closed. A refusal is never turned into
//! the orchestrator's folder: the caller decides.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum TreeError {
    /// The worker's name cannot name a folder.
    InvalidWorker { worker: String },
    /// The folder for trees lies inside a repository.
    TreesInRepository { dir: String, repository: String },
    /// The worker's folder is there and is not its own tree; never adopted,
    /// never replaced.
    Occupied {
        folder: String,
        worker: String,
        branch: String,
        why: String,
    },
    /// git could not do what it was asked: the operation, and git's words.
    Git { operation: String, why: String },
    /// A file or folder of the trees' own could not be read or written.
    Files { path: String, why: String },
}

impl fmt::Display for TreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for TreeError {}

impl Diagnostic for TreeError {
    fn code(&self) -> &str {
        match self {
            TreeError::InvalidWorker { .. } => code!("invalid-worker"),
            TreeError::TreesInRepository { .. } => code!("trees-in-repository"),
            TreeError::Occupied { .. } => code!("occupied"),
            TreeError::Git { .. } => code!("git"),
            TreeError::Files { .. } => code!("files"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            TreeError::InvalidWorker { worker } => vec![("worker", worker.as_str().into())],
            TreeError::TreesInRepository { dir, repository } => vec![
                ("dir", dir.as_str().into()),
                ("repository", repository.as_str().into()),
            ],
            TreeError::Occupied {
                folder,
                worker,
                branch,
                why,
            } => vec![
                ("folder", folder.as_str().into()),
                ("worker", worker.as_str().into()),
                ("branch", branch.as_str().into()),
                ("why", why.as_str().into()),
            ],
            TreeError::Git { operation, why } => vec![
                ("operation", operation.as_str().into()),
                ("why", why.as_str().into()),
            ],
            TreeError::Files { path, why } => {
                vec![("path", path.as_str().into()), ("why", why.as_str().into())]
            }
        }
    }
}

/// One value of every error, for the catalog test.
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(TreeError::InvalidWorker {
            worker: "../x".into(),
        }),
        Box::new(TreeError::TreesInRepository {
            dir: "/r/trees".into(),
            repository: "/r".into(),
        }),
        Box::new(TreeError::Occupied {
            folder: "/t/s".into(),
            worker: "s".into(),
            branch: "ctxloom/s".into(),
            why: "it is not a tree of this repository".into(),
        }),
        Box::new(TreeError::Git {
            operation: "add a worktree".into(),
            why: "fatal".into(),
        }),
        Box::new(TreeError::Files {
            path: "/t/s.base".into(),
            why: "denied".into(),
        }),
    ]
}

#[cfg(test)]
#[path = "error.test.rs"]
mod tests;
