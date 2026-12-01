//! A projector that failed to fill a gap in a stream and has not caught up
//! since: what it answers for that stream may be out of date. Said as a
//! standing warning (`Daemon.warnings`, every answer's `WARNING_METADATA`),
//! one for each stream it is behind on, derived from the fold itself
//! ([`held_projection::Held::behind`]), and gone once a fold passes the
//! missing range.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};
use daemon_proto::v1;
use held_projection::Behind;

/// The projector `projector` is missing the events `from..to` of the stream
/// `domain`/`root` (hex).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectionBehind {
    pub projector: String,
    pub domain: String,
    pub root: String,
    pub from: u64,
    pub to: u64,
}

impl From<Behind> for ProjectionBehind {
    fn from(behind: Behind) -> ProjectionBehind {
        ProjectionBehind {
            projector: behind.projector.to_string(),
            domain: behind.domain,
            root: behind.root,
            from: behind.from,
            to: behind.to,
        }
    }
}

impl ProjectionBehind {
    /// The notice `Daemon.warnings` carries: its code, its args and its
    /// en-US text.
    pub fn notice(&self) -> v1::Notice {
        v1::Notice {
            code: self.code().to_string(),
            args: run_application::client::flat_args(self),
            text: self.to_string(),
        }
    }
}

impl fmt::Display for ProjectionBehind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for ProjectionBehind {}

impl Diagnostic for ProjectionBehind {
    fn code(&self) -> &str {
        code!("projection-behind")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![
            ("projector", self.projector.as_str().into()),
            ("domain", self.domain.as_str().into()),
            ("root", self.root.as_str().into()),
            ("from", self.from.to_string().as_str().into()),
            ("to", self.to.to_string().as_str().into()),
        ]
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn samples() -> Vec<Box<dyn Diagnostic>> {
    vec![Box::new(ProjectionBehind {
        projector: "session-index".to_string(),
        domain: "sessions".to_string(),
        root: "0123456789abcdef0123456789abcdef".to_string(),
        from: 3,
        to: 7,
    })]
}

#[cfg(test)]
#[path = "projection_behind.test.rs"]
mod tests;
