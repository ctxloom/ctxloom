//! A project command's refusal as the client reads it, typed from the wire
//! message (`projects-proto`) alone: the client names no daemon-side crate.
//!
//! The codes and args are the projects domain's catalog (`projects` crate,
//! `ProjectRejection`), which tells them in words; this crate's test holds
//! each to a message of the catalogs a client carries, using its args.

use std::fmt;

use coded_diagnostic::{Arg, Diagnostic};

/// A refused project registration or naming.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum ProjectRefusal {
    /// A registration of a project that has no harp yet.
    NotNamed { project_id: String },
    /// A recheck whose repository's root commit is not the one registered.
    IdentityChanged {
        project: String,
        root: String,
        registered_commit: String,
        found_commit: String,
    },
    /// A recheck that expected another harp than the registered one.
    HarpMismatch { project: String, expected: String },
}

impl fmt::Display for ProjectRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for ProjectRefusal {
    fn code(&self) -> &str {
        match self {
            ProjectRefusal::NotNamed { .. } => "projects-not-named",
            ProjectRefusal::IdentityChanged { .. } => "projects-identity-changed",
            ProjectRefusal::HarpMismatch { .. } => "projects-harp-mismatch",
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            ProjectRefusal::NotNamed { project_id } => {
                vec![("project_id", project_id.as_str().into())]
            }
            ProjectRefusal::IdentityChanged {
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
            ProjectRefusal::HarpMismatch { project, expected } => vec![
                ("project", project.as_str().into()),
                ("expected", expected.as_str().into()),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each project refusal's code has a message in the catalogs a client
    /// carries, and that message uses exactly the refusal's args: the codes
    /// here are the projects domain's, written out so the client names no
    /// daemon-side crate.
    #[test]
    fn test_every_project_refusal_is_a_message_of_the_catalog_with_its_args() {
        let refusals = [
            ProjectRefusal::NotNamed {
                project_id: "p".to_string(),
            },
            ProjectRefusal::IdentityChanged {
                project: "projects/p".to_string(),
                root: "/r".to_string(),
                registered_commit: "a".to_string(),
                found_commit: "b".to_string(),
            },
            ProjectRefusal::HarpMismatch {
                project: "projects/p".to_string(),
                expected: "q".to_string(),
            },
        ];
        let catalogs: Vec<&str> = sessions_application::CATALOGS
            .iter()
            .map(|(_, c)| *c)
            .collect();
        for refusal in refusals {
            let line = catalogs
                .iter()
                .flat_map(|c| c.lines())
                .find(|l| l.starts_with(&format!("{} =", refusal.code())))
                .unwrap_or_else(|| panic!("{} has no message", refusal.code()));
            for (name, _) in refusal.args() {
                assert!(line.contains(&format!("${name}")), "{line}: no ${name}");
            }
            assert_eq!(
                line.matches('$').count(),
                refusal.args().len(),
                "{line} uses another count of args"
            );
        }
    }
}
