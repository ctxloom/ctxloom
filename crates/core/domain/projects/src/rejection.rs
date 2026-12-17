//! Why a command to a project was refused: a stable
//! crate-prefixed code, args and an en-US message.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// A refused project command.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ProjectRejection {
    /// A project id that is no harp (ruling K4: the id IS the harp); `reason` is the grammar's.
    HarpInvalid { harp: String, reason: String },
    /// A recheck of a registered project whose repository's root commit is
    /// not the one registered (owner, 2026-11-12): `project` is the
    /// registered project's resource name.
    IdentityChanged {
        project: String,
        root: String,
        registered_commit: String,
        found_commit: String,
    },
}

impl fmt::Display for ProjectRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for ProjectRejection {
    fn code(&self) -> &str {
        match self {
            ProjectRejection::HarpInvalid { .. } => code!("harp-invalid"),
            ProjectRejection::IdentityChanged { .. } => code!("identity-changed"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            ProjectRejection::HarpInvalid { harp, reason } => vec![
                ("harp", harp.as_str().into()),
                ("reason", reason.as_str().into()),
            ],
            ProjectRejection::IdentityChanged {
                project,
                root,
                registered_commit,
                found_commit,
            } => vec![
                ("project", project.as_str().into()),
                ("root", root.as_str().into()),
                ("registered_commit", registered_commit.as_str().into()),
                ("found_commit", found_commit.as_str().into()),
            ],
        }
    }
}

/// This crate's en-US messages, its name first: what an edge's catalog
/// embeds to render its diagnostics.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every rejection, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(ProjectRejection::HarpInvalid {
            harp: "a/b".to_string(),
            reason: "separator".to_string(),
        }),
        Box::new(ProjectRejection::IdentityChanged {
            project: "projects/calm-otter".to_string(),
            root: "/work/calm".to_string(),
            registered_commit: "a".repeat(40),
            found_commit: "b".repeat(40),
        }),
    ]
}
