//! How current a read is, said only when it is not: a read answered from a
//! projection that is BEHIND (a gap fill failed and no fold has passed it,
//! [`held_projection::Held::behind`]) carries the newest instant that
//! projection folded on the streams it is behind on, as a read notice
//! (`NOTICE_METADATA`). A read answered from a projection that is caught up
//! says nothing.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};
use daemon_proto::v1;
use held_projection::Behind;

/// What `projector` answered was current as of `time` (RFC 3339, UTC) on
/// the streams it is behind on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsOf {
    pub projector: String,
    pub time: String,
}

impl AsOf {
    /// The notices the reads of `projectors` carry given where the daemon's
    /// projections are behind: one for each of them that is, naming the
    /// newest instant it folded on the streams it is behind on. A behind
    /// projector that folded nothing of them names none and says nothing.
    pub fn of_reads(projectors: &[&str], behind: &[Behind]) -> Vec<v1::Notice> {
        projectors
            .iter()
            .filter_map(|projector| {
                let newest = behind
                    .iter()
                    .filter(|behind| behind.projector == *projector)
                    .filter_map(|behind| behind.as_of)
                    .max_by_key(|at| (at.seconds, at.nanos))?;
                Some(
                    AsOf {
                        projector: (*projector).to_string(),
                        time: session_index::stamp::rfc3339(newest),
                    }
                    .notice(),
                )
            })
            .collect()
    }

    /// The notice: its code, its args and its en-US text.
    pub fn notice(&self) -> v1::Notice {
        v1::Notice {
            code: self.code().to_string(),
            args: run_application::client::flat_args(self),
            text: self.to_string(),
        }
    }
}

impl fmt::Display for AsOf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for AsOf {}

impl Diagnostic for AsOf {
    fn code(&self) -> &str {
        code!("as-of")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![
            ("projector", self.projector.as_str().into()),
            ("time", self.time.as_str().into()),
        ]
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn samples() -> Vec<Box<dyn Diagnostic>> {
    vec![Box::new(AsOf {
        projector: "session-index".to_string(),
        time: "2026-11-30T12:00:00Z".to_string(),
    })]
}

#[cfg(test)]
#[path = "as_of.test.rs"]
mod tests;
