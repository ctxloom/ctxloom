//! Why a workspace was refused.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum WorktreeError {
    /// The agent's checkout path is occupied by something that cannot be
    /// shown to be its own earlier checkout. Never adopted, never a degrade.
    Unadoptable {
        path: String,
        branch: String,
        why: String,
    },
    /// A session's work directory could not be read.
    Unreadable { path: String, why: String },
    /// A git invocation did not finish within its limit; it was killed. The
    /// run is not degraded to the live directory: a hung git says nothing
    /// about whether a worktree could be made.
    GitTimedOut { command: String, timeout: String },
    /// The library's version control could not do what it was asked: the
    /// operation, and git's own words.
    LibraryVcs { operation: String, why: String },
    /// A path the step left no longer holds what the step wrote (another
    /// writer replaced or removed it): nothing was recorded, so the other
    /// writer's bytes are never recorded under this step's request.
    StepChanged { path: String },
    /// Another change moved `HEAD` after this revision began and before it
    /// was made: nothing of this one was recorded, and its files are as they
    /// were in the tree.
    HeadMoved { tree: String },
    /// A file's mode could not be told: it was to keep the mode it had in a
    /// tree ctxloom does not own, whose revisions say nothing of it. It was
    /// not recorded plain.
    ModeUnknown { tree: String },
    /// The tree's lock was not given up within the wait: another step is
    /// recording a change in it.
    TreeLocked { tree: String, why: String },
}

impl fmt::Display for WorktreeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for WorktreeError {
    fn code(&self) -> &str {
        match self {
            WorktreeError::Unadoptable { .. } => code!("unadoptable"),
            WorktreeError::Unreadable { .. } => code!("unreadable"),
            WorktreeError::GitTimedOut { .. } => code!("git-timed-out"),
            WorktreeError::LibraryVcs { .. } => code!("library-vcs"),
            WorktreeError::TreeLocked { .. } => code!("tree-locked"),
            WorktreeError::StepChanged { .. } => code!("step-changed"),
            WorktreeError::HeadMoved { .. } => code!("head-moved"),
            WorktreeError::ModeUnknown { .. } => code!("mode-unknown"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            WorktreeError::Unadoptable { path, branch, why } => vec![
                ("path", path.as_str().into()),
                ("branch", branch.as_str().into()),
                ("why", why.as_str().into()),
            ],
            WorktreeError::Unreadable { path, why } => {
                vec![("path", path.as_str().into()), ("why", why.as_str().into())]
            }
            WorktreeError::GitTimedOut { command, timeout } => vec![
                ("command", command.as_str().into()),
                ("timeout", timeout.as_str().into()),
            ],
            WorktreeError::LibraryVcs { operation, why } => vec![
                ("operation", operation.as_str().into()),
                ("why", why.as_str().into()),
            ],
            WorktreeError::StepChanged { path } => vec![("path", path.as_str().into())],
            WorktreeError::HeadMoved { tree } | WorktreeError::ModeUnknown { tree } => {
                vec![("tree", tree.as_str().into())]
            }
            WorktreeError::TreeLocked { tree, why } => {
                vec![("tree", tree.as_str().into()), ("why", why.as_str().into())]
            }
        }
    }
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every error this crate defines, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(WorktreeError::Unadoptable {
            path: "/work/ctxloom-wt-a".to_string(),
            branch: "ctxloom/a".to_string(),
            why: "it is not a registered worktree".to_string(),
        }),
        Box::new(WorktreeError::Unreadable {
            path: "/work".to_string(),
            why: "permission denied".to_string(),
        }),
        Box::new(WorktreeError::GitTimedOut {
            command: "worktree".to_string(),
            timeout: "30s".to_string(),
        }),
        Box::new(WorktreeError::LibraryVcs {
            operation: "commit".to_string(),
            why: "nothing to commit".to_string(),
        }),
        Box::new(WorktreeError::StepChanged {
            path: "content/bundles/v2/demo/bundle.yaml".to_string(),
        }),
        Box::new(WorktreeError::HeadMoved {
            tree: "/home/alice/.ctxloom/library".to_string(),
        }),
        Box::new(WorktreeError::ModeUnknown {
            tree: "/home/alice/project/.ctxloom".to_string(),
        }),
        Box::new(WorktreeError::TreeLocked {
            tree: "/home/alice/.ctxloom/library".to_string(),
            why: "timed out".to_string(),
        }),
    ]
}
