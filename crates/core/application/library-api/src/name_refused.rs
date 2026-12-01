//! Why a full resource name a command was given is not taken (AIP-122): it
//! has no shape ctxloom names anything by, it names another kind of
//! resource than the one asked for, or it is in a project other than the
//! one the command acts on. Each is a refusal, said before any daemon is
//! asked; a name that is taken is read by [`crate::names`].

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// A full resource name that is not taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NameRefused {
    /// It begins as a resource name does but is none ctxloom gives.
    Malformed { name: String },
    /// It names a `found`, and an `expected` is asked for.
    WrongKind {
        name: String,
        expected: &'static str,
        found: &'static str,
    },
    /// It is in `project`, and the command acts on `acting` (a name in
    /// another project is never resolved there silently).
    ForeignProject {
        name: String,
        project: String,
        acting: String,
    },
}

impl fmt::Display for NameRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for NameRefused {}

impl Diagnostic for NameRefused {
    fn code(&self) -> &str {
        match self {
            NameRefused::Malformed { .. } => code!("name-malformed"),
            NameRefused::WrongKind { .. } => code!("name-wrong-kind"),
            NameRefused::ForeignProject { .. } => code!("name-foreign-project"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            NameRefused::Malformed { name } => vec![("name", name.as_str().into())],
            NameRefused::WrongKind {
                name,
                expected,
                found,
            } => vec![
                ("name", name.as_str().into()),
                ("expected", (*expected).into()),
                ("found", (*found).into()),
            ],
            NameRefused::ForeignProject {
                name,
                project,
                acting,
            } => vec![
                ("name", name.as_str().into()),
                ("project", project.as_str().into()),
                ("acting", acting.as_str().into()),
            ],
        }
    }
}

/// One value of every refusal, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(NameRefused::Malformed {
            name: "projects/calm-otter/agents".to_string(),
        }),
        Box::new(NameRefused::WrongKind {
            name: "projects/calm-otter/agents/dev".to_string(),
            expected: "profile",
            found: "agent",
        }),
        Box::new(NameRefused::ForeignProject {
            name: "projects/able-baker/agents/dev".to_string(),
            project: "projects/able-baker".to_string(),
            acting: "projects/calm-otter".to_string(),
        }),
    ]
}

#[cfg(test)]
#[path = "name_refused.test.rs"]
mod tests;
