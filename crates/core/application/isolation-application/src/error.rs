//! Why an isolation use case did not complete.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};
use exit_code::{Exit, ExitClass};
use isolation_ports::Failure;

#[derive(Debug)]
pub enum IsolationError {
    /// A worktree command named a session that has no directory.
    NoSession { harp: String },
    /// `session worktrees purge --yes` removed nothing: an action that
    /// changed nothing refuses, so an unattended run cannot be mistaken for
    /// one that cleaned up.
    NothingRemoved {
        harp: String,
        spared: u64,
        skipped: u64,
    },
    /// `session remove` of a session holding a worktree it cannot prove
    /// safe to remove (spared: work in it; skipped: its owner not proven
    /// ended, or its repository unresolved). A session goes whole or not at
    /// all, so nothing was removed.
    KeepsSession {
        harp: String,
        spared: u64,
        skipped: u64,
    },
    /// An adapter's own failure.
    Adapter(Failure),
}

impl ExitClass for IsolationError {
    /// How a command this ends exits (ruling 152): refused (48) when the
    /// request declines against the line or the machine's state (nothing
    /// removed, a session nobody has, a session its worktrees keep); failed
    /// (32) when an adapter broke. Fatal findings (49) are the run plan's
    /// alone.
    fn exit(&self) -> Exit {
        match self {
            IsolationError::Adapter(_) => Exit::FAILED,
            IsolationError::NothingRemoved { .. }
            | IsolationError::KeepsSession { .. }
            | IsolationError::NoSession { .. } => Exit::REFUSED,
        }
    }
}

impl fmt::Display for IsolationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for IsolationError {
    fn code(&self) -> &str {
        match self {
            IsolationError::NoSession { .. } => code!("no-session"),
            IsolationError::NothingRemoved { .. } => code!("nothing-removed"),
            IsolationError::KeepsSession { .. } => code!("keeps-session"),
            IsolationError::Adapter(cause) => cause.code(),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            IsolationError::NoSession { harp } => vec![("harp", harp.as_str().into())],
            IsolationError::NothingRemoved {
                harp,
                spared,
                skipped,
            }
            | IsolationError::KeepsSession {
                harp,
                spared,
                skipped,
            } => vec![
                ("harp", harp.as_str().into()),
                ("spared", (*spared).into()),
                ("skipped", (*skipped).into()),
            ],
            IsolationError::Adapter(cause) => cause.args(),
        }
    }
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// Every catalog this crate's diagnostics are rendered from: its own and the
/// decision table's findings'.
pub const CATALOGS: [(&str, &str); 2] = [EN_US, isolation_axes::EN_US];

/// One value of every error this crate defines (not the wrapper, whose code
/// is its cause's), for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let mut all: Vec<Box<dyn Diagnostic>> = vec![
        Box::new(IsolationError::NoSession {
            harp: "amber-swift-owl".to_string(),
        }),
        Box::new(IsolationError::NothingRemoved {
            harp: "amber-swift-owl".to_string(),
            spared: 1,
            skipped: 2,
        }),
        Box::new(IsolationError::KeepsSession {
            harp: "amber-swift-owl".to_string(),
            spared: 1,
            skipped: 0,
        }),
    ];
    all.extend(isolation_axes::diagnostic_samples());
    all
}
