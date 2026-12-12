//! Why a command to a project or its harp claim was refused: a stable
//! crate-prefixed code, args and an en-US message.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// A refused project command.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ProjectRejection {
    /// A harp that cannot be a project's name; `reason` is the grammar's.
    HarpInvalid { harp: String, reason: String },
    /// A claim on a project harp another project holds (S54).
    NameTaken { harp: String },
    /// A registration of a project that has no harp yet.
    NotNamed { project_id: String },
    /// A recheck of a registered project whose repository's root commit is
    /// not the one registered (owner, 2026-11-12): `project` is the
    /// registered project's resource name.
    IdentityChanged {
        project: String,
        root: String,
        registered_commit: String,
        found_commit: String,
    },
    /// A recheck that expected another harp than the registered project's.
    HarpMismatch { project: String, expected: String },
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
            ProjectRejection::NameTaken { .. } => code!("name-taken"),
            ProjectRejection::NotNamed { .. } => code!("not-named"),
            ProjectRejection::IdentityChanged { .. } => code!("identity-changed"),
            ProjectRejection::HarpMismatch { .. } => code!("harp-mismatch"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            ProjectRejection::HarpInvalid { harp, reason } => vec![
                ("harp", harp.as_str().into()),
                ("reason", reason.as_str().into()),
            ],
            ProjectRejection::NameTaken { harp } => vec![("harp", harp.as_str().into())],
            ProjectRejection::NotNamed { project_id } => {
                vec![("project_id", project_id.as_str().into())]
            }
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
            ProjectRejection::HarpMismatch { project, expected } => vec![
                ("project", project.as_str().into()),
                ("expected", expected.as_str().into()),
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
        Box::new(ProjectRejection::NameTaken {
            harp: "amber-swift-owl".to_string(),
        }),
        Box::new(ProjectRejection::NotNamed {
            project_id: "calm-otter".to_string(),
        }),
        Box::new(ProjectRejection::IdentityChanged {
            project: "projects/calm-otter".to_string(),
            root: "/work/calm".to_string(),
            registered_commit: "a".repeat(40),
            found_commit: "b".repeat(40),
        }),
        Box::new(ProjectRejection::HarpMismatch {
            project: "projects/calm-otter".to_string(),
            expected: "far-heron".to_string(),
        }),
    ]
}
