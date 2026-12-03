//! The refusal of a worktree that cannot be had. A worktree is never replaced
//! by the live project: the run is refused (exit 49) and says why.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

/// A worktree workspace was demanded and none can be had in `project`: it is
/// not a git repository, it names no checkouts directory, or adding the
/// checkout failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreeUnavailable {
    pub project: String,
    pub why: String,
}

impl fmt::Display for WorktreeUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for WorktreeUnavailable {}

impl Diagnostic for WorktreeUnavailable {
    fn code(&self) -> &str {
        code!("worktree-unavailable")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![
            ("project", self.project.as_str().into()),
            ("why", self.why.as_str().into()),
        ]
    }
}

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![Box::new(WorktreeUnavailable {
        project: "/p".to_string(),
        why: "not a git repository".to_string(),
    })]
}
