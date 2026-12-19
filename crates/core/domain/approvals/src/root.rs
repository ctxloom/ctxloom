//! An ask's name and its resource name.

/// Every ask's name begins with it (Q7): no session's name may
/// (`sessions::validate_session_name`).
pub const ASK_PREFIX: &str = "ask-";

/// The ask's name from the two words derived from its request id (`tidy-wren`):
/// `ask-tidy-wren`.
pub fn ask_name(words: &str) -> String {
    format!("{ASK_PREFIX}{words}")
}

/// An approval's resource name, `projects/{project}/approvals/{ask}`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ApprovalName {
    /// The project's harp.
    pub project: String,
    /// The ask's name.
    pub ask: String,
}

impl ApprovalName {
    /// `name` read as `projects/{project}/approvals/{ask}`; none otherwise.
    pub fn parse(name: &str) -> Option<ApprovalName> {
        let rest = name.strip_prefix("projects/")?;
        let (project, ask) = rest.split_once("/approvals/")?;
        let plain = |s: &str| !s.is_empty() && !s.contains('/');
        (plain(project) && plain(ask)).then(|| ApprovalName {
            project: project.to_string(),
            ask: ask.to_string(),
        })
    }
}

impl std::fmt::Display for ApprovalName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "projects/{}/approvals/{}", self.project, self.ask)
    }
}

#[cfg(test)]
#[path = "root.test.rs"]
mod tests;
