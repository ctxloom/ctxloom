//! What opencode says of a plan (owner ruling 168): advisory notices, never
//! a refusal.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};
use run_ports::{Advice, Planned};

/// A notice of opencode's on what the plan resolved for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpencodeNotice {
    /// The agent sets no model, so opencode chooses its own: its fallback
    /// can be a model without tool support ("no endpoints found that support
    /// tool use"), which ends the run's first turn.
    NoModel { agent: String },
    /// The opencode binary says a version other than the one ctxloom's
    /// plugins are written against; the session still launches.
    VersionMismatch { pinned: String, found: String },
    /// The opencode binary's version could not be read; the session still
    /// launches.
    VersionUnreadable { pinned: String, why: String },
    /// An MCP server reads a variable (`{env:NAME}`) whose value holds a character that breaks the
    /// JSON config opencode pastes it into (a double quote, a backslash or a line break): the
    /// server is not carried. By server, variable and the character's name (`quote`,
    /// `backslash`, `newline`), never the value.
    ValueUnreadable {
        server: String,
        variable: String,
        why: String,
    },
}

impl fmt::Display for OpencodeNotice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for OpencodeNotice {
    fn code(&self) -> &str {
        match self {
            OpencodeNotice::NoModel { .. } => code!("no-model"),
            OpencodeNotice::VersionMismatch { .. } => code!("version-mismatch"),
            OpencodeNotice::VersionUnreadable { .. } => code!("version-unreadable"),
            OpencodeNotice::ValueUnreadable { .. } => code!("value-unreadable"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            OpencodeNotice::NoModel { agent } => vec![("agent", agent.as_str().into())],
            OpencodeNotice::VersionMismatch { pinned, found } => {
                vec![
                    ("pinned", pinned.as_str().into()),
                    ("found", found.as_str().into()),
                ]
            }
            OpencodeNotice::VersionUnreadable { pinned, why } => {
                vec![
                    ("pinned", pinned.as_str().into()),
                    ("why", why.as_str().into()),
                ]
            }
            OpencodeNotice::ValueUnreadable {
                server,
                variable,
                why,
            } => vec![
                ("server", server.as_str().into()),
                ("variable", variable.as_str().into()),
                ("why", why.as_str().into()),
            ],
        }
    }
}

/// What opencode says of `planned`: an agent with no model is told opencode
/// chooses its own. A run with no agent has no `agents.<agent>` key to name,
/// and is told nothing.
pub(crate) fn advise(planned: &Planned) -> Vec<Advice> {
    if planned.agent.is_empty() || !planned.model.is_empty() {
        return Vec::new();
    }
    vec![Box::new(OpencodeNotice::NoModel {
        agent: planned.agent.clone(),
    })]
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every notice, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![
        Box::new(OpencodeNotice::NoModel {
            agent: "dev".to_string(),
        }),
        Box::new(OpencodeNotice::VersionMismatch {
            pinned: "1.18.4".to_string(),
            found: "1.0.0".to_string(),
        }),
        Box::new(OpencodeNotice::VersionUnreadable {
            pinned: "1.18.4".to_string(),
            why: "no such file".to_string(),
        }),
        Box::new(OpencodeNotice::ValueUnreadable {
            server: "docs".to_string(),
            variable: "WORK_KEY".to_string(),
            why: "quote".to_string(),
        }),
        Box::new(crate::FeedFailure::NotReady {
            path: "/tmp/ctxloom-run.json".to_string(),
        }),
        Box::new(crate::FeedFailure::Foreign {
            url: "http://203.0.113.9:4096".to_string(),
        }),
        Box::new(crate::FeedFailure::Unconfirmed {
            url: "http://127.0.0.1:4096/session/ses_x/prompt_async".to_string(),
            detail: "connection reset".to_string(),
        }),
        Box::new(crate::FeedFailure::Unreachable {
            url: "http://127.0.0.1:4096".to_string(),
            detail: "connection refused".to_string(),
        }),
        Box::new(crate::FeedFailure::Refused {
            url: "http://127.0.0.1:4096/session".to_string(),
            status: 401,
        }),
        Box::new(crate::FeedFailure::Unreadable {
            url: "http://127.0.0.1:4096/session".to_string(),
            detail: "expected value".to_string(),
        }),
    ]
}

#[cfg(test)]
#[path = "advice.test.rs"]
mod tests;
