//! Why a `session` command did not complete at the command line, before or
//! after the application ran.

use std::fmt;

use cli_support::{Exit, ExitClass};
use coded_diagnostic::{code, Arg, Diagnostic};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum CliFault {
    /// A `--state` that is not a state (Go: `checkSessionState`).
    BadState { value: String, states: String },
    /// The runtime commands block on could not start.
    Runtime { ext_err_txt: String },
    /// The answer could not be written.
    Output { ext_err_txt: String },
    /// A sweep that acted had actions that failed; its report says which.
    SweepFailed { count: u64 },
    /// A prune the daemon refused for some session (a run still open): its report says which.
    PruneRefused { count: u64 },
    /// `deck --sort` named a column it has none of (DRAFT).
    DeckSortColumn { value: String, columns: String },
    /// `deck --tree` with no session to root it (DRAFT).
    DeckTreeWithoutSession,
    /// `deck --all` with a session to watch, which names one project's (DRAFT).
    DeckAllWithSession,
    /// `deck --format text` off a terminal: a screen needs one (DRAFT).
    DeckNeedsTerminal,
    /// `deck` was asked to watch a session the project does not have (DRAFT).
    DeckSessionUnknown { name: String },
    /// A verb that destroys event-store history, in the default build: shown, and refused.
    NotInThisBuild { verb: String },
}

impl ExitClass for CliFault {
    /// How the command exits: refused (48), a request invalid on its own
    /// content, or failed (32).
    fn exit(&self) -> Exit {
        match self {
            CliFault::BadState { .. }
            | CliFault::DeckSortColumn { .. }
            | CliFault::DeckTreeWithoutSession
            | CliFault::DeckAllWithSession
            | CliFault::DeckNeedsTerminal
            | CliFault::DeckSessionUnknown { .. }
            | CliFault::PruneRefused { .. }
            | CliFault::NotInThisBuild { .. } => Exit::REFUSED,
            CliFault::Runtime { .. } | CliFault::Output { .. } | CliFault::SweepFailed { .. } => {
                Exit::FAILED
            }
        }
    }
}

impl fmt::Display for CliFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for CliFault {
    fn code(&self) -> &str {
        match self {
            CliFault::BadState { .. } => code!("bad-state"),
            CliFault::Runtime { .. } => code!("runtime"),
            CliFault::Output { .. } => code!("output"),
            CliFault::SweepFailed { .. } => code!("sweep-failed"),
            CliFault::PruneRefused { .. } => code!("prune-refused"),
            CliFault::DeckSortColumn { .. } => code!("deck-unknown-sort-column"),
            CliFault::DeckTreeWithoutSession => code!("deck-tree-without-session"),
            CliFault::DeckAllWithSession => code!("deck-all-with-session"),
            CliFault::DeckNeedsTerminal => code!("deck-needs-terminal"),
            CliFault::DeckSessionUnknown { .. } => code!("deck-session-unknown"),
            CliFault::NotInThisBuild { .. } => code!("not-in-this-build"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            CliFault::BadState { value, states } => vec![
                ("value", value.as_str().into()),
                ("states", states.as_str().into()),
            ],
            CliFault::Runtime { ext_err_txt } | CliFault::Output { ext_err_txt } => {
                vec![("ext_err_txt", ext_err_txt.as_str().into())]
            }
            CliFault::SweepFailed { count } | CliFault::PruneRefused { count } => {
                vec![("count", (*count).into())]
            }
            CliFault::DeckSortColumn { value, columns } => vec![
                ("value", value.as_str().into()),
                ("columns", columns.as_str().into()),
            ],
            CliFault::DeckSessionUnknown { name } => vec![("name", name.as_str().into())],
            CliFault::NotInThisBuild { verb } => vec![("verb", verb.as_str().into())],
            CliFault::DeckTreeWithoutSession
            | CliFault::DeckAllWithSession
            | CliFault::DeckNeedsTerminal => Vec::new(),
        }
    }
}

/// A close of a session that was closed already (slice 4 U3): said beside
/// the session's json, as its text says it on the answer's line.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct AlreadyClosed {
    pub harp: String,
}

impl fmt::Display for AlreadyClosed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for AlreadyClosed {
    fn code(&self) -> &str {
        code!("already-closed")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![("harp", self.harp.as_str().into())]
    }
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every fault, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let faults: Vec<Box<dyn Diagnostic>> = vec![
        Box::new(CliFault::BadState {
            value: "running".to_string(),
            states: "live, ended, unknown".to_string(),
        }),
        Box::new(CliFault::Runtime {
            ext_err_txt: "no timer".to_string(),
        }),
        Box::new(CliFault::Output {
            ext_err_txt: "broken pipe".to_string(),
        }),
        Box::new(CliFault::SweepFailed { count: 2 }),
        Box::new(CliFault::PruneRefused { count: 1 }),
        Box::new(CliFault::DeckSortColumn {
            value: "mood".to_string(),
            columns: "name, state, agent, profile, engine, owner, started".to_string(),
        }),
        Box::new(CliFault::DeckTreeWithoutSession),
        Box::new(CliFault::DeckAllWithSession),
        Box::new(CliFault::DeckNeedsTerminal),
        Box::new(CliFault::DeckSessionUnknown {
            name: "projects/p/sessions/amber-swift-owl".to_string(),
        }),
        Box::new(CliFault::NotInThisBuild {
            verb: "session remove".to_string(),
        }),
        Box::new(AlreadyClosed {
            harp: "brisk-copper-moth".to_string(),
        }),
    ];
    faults.into_iter().chain(crate::text::samples()).collect()
}

#[cfg(test)]
#[path = "error.test.rs"]
mod tests;
