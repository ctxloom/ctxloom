//! Why a command to a library tree was refused.

use std::collections::BTreeMap;
use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum LibraryTreeRejection {
    /// The file's content is not the one the plan was evaluated on: the
    /// plan's `expected` content id, the `found` one (empty: no file).
    PlanStale {
        path: String,
        expected: String,
        found: String,
    },
    /// Another intent, not yet applied, covers the path (or one above or
    /// below it), and was recorded within [`crate::PENDING_BOUND_SECONDS`].
    PathPending { path: String, request_id: String },
    /// The intent is held by the writer that asked to abandon it: its writer
    /// is current, so it is not abandoned.
    IntentLive { request_id: String },
    /// Something is already at the path.
    ResourceExists { path: String },
    /// Nothing is at the path.
    NoSuchResource { path: String },
    /// The path is the built-in bundle's (ruling 127).
    BuiltinReadOnly { bundle: String },
    /// The plan failed (L14): its own diagnostic's code and args, which ARE
    /// this rejection's, so the person is told that diagnostic's message
    /// from its own catalog.
    PlanRejected {
        code: String,
        args: BTreeMap<String, String>,
    },
    /// The change would change more than one file (T29, D14): each, below
    /// its bundle.
    OneChangePerCall { paths: Vec<String> },
    /// No trash slot of the request is in the state (purged already).
    NoSuchSlot { request_id: String },
    /// The slot is younger than [`crate::KEEP_DAYS`] (G12).
    SlotNotDue { request_id: String, age_days: u32 },
}

impl fmt::Display for LibraryTreeRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for LibraryTreeRejection {
    fn code(&self) -> &str {
        match self {
            LibraryTreeRejection::PlanStale { .. } => code!("plan-stale"),
            LibraryTreeRejection::PathPending { .. } => code!("path-pending"),
            LibraryTreeRejection::IntentLive { .. } => code!("intent-live"),
            LibraryTreeRejection::ResourceExists { .. } => code!("resource-exists"),
            LibraryTreeRejection::NoSuchResource { .. } => code!("no-such-resource"),
            LibraryTreeRejection::BuiltinReadOnly { .. } => code!("builtin-read-only"),
            LibraryTreeRejection::PlanRejected { code, .. } => code,
            LibraryTreeRejection::OneChangePerCall { .. } => code!("one-change-per-call"),
            LibraryTreeRejection::NoSuchSlot { .. } => code!("no-such-slot"),
            LibraryTreeRejection::SlotNotDue { .. } => code!("slot-not-due"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            LibraryTreeRejection::PlanStale {
                path,
                expected,
                found,
            } => vec![
                ("path", path.as_str().into()),
                ("expected", expected.as_str().into()),
                ("found", found.as_str().into()),
            ],
            LibraryTreeRejection::PathPending { path, request_id } => vec![
                ("path", path.as_str().into()),
                ("request_id", request_id.as_str().into()),
            ],
            LibraryTreeRejection::ResourceExists { path }
            | LibraryTreeRejection::NoSuchResource { path } => vec![("path", path.as_str().into())],
            LibraryTreeRejection::BuiltinReadOnly { bundle } => {
                vec![("bundle", bundle.as_str().into())]
            }
            LibraryTreeRejection::PlanRejected { args, .. } => args
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str().into()))
                .collect(),
            LibraryTreeRejection::OneChangePerCall { paths } => vec![
                ("count", paths.len().into()),
                ("paths", paths.join(", ").into()),
            ],
            LibraryTreeRejection::IntentLive { request_id }
            | LibraryTreeRejection::NoSuchSlot { request_id } => {
                vec![("request_id", request_id.as_str().into())]
            }
            LibraryTreeRejection::SlotNotDue {
                request_id,
                age_days,
            } => vec![
                ("request_id", request_id.as_str().into()),
                ("age_days", (*age_days).into()),
            ],
        }
    }
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every rejection with a message of this crate's, for the
/// catalog test (a plan's rejection speaks in its own crate's words).
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    let path = || "content/bundles/v2/demo/bundle.yaml".to_string();
    vec![
        Box::new(LibraryTreeRejection::PlanStale {
            path: path(),
            expected: "a1".to_string(),
            found: "b2".to_string(),
        }),
        Box::new(LibraryTreeRejection::PathPending {
            path: path(),
            request_id: "01a1ecdd-5f31-75fa-8782-789facb7078e".to_string(),
        }),
        Box::new(LibraryTreeRejection::IntentLive {
            request_id: "01a1ecdd-5f31-75fa-8782-789facb7078e".to_string(),
        }),
        Box::new(LibraryTreeRejection::ResourceExists { path: path() }),
        Box::new(LibraryTreeRejection::NoSuchResource { path: path() }),
        Box::new(LibraryTreeRejection::BuiltinReadOnly {
            bundle: "ctxloom".to_string(),
        }),
        Box::new(LibraryTreeRejection::OneChangePerCall {
            paths: vec!["fragments/a.md".to_string(), "fragments/b.md".to_string()],
        }),
        Box::new(LibraryTreeRejection::NoSuchSlot {
            request_id: "01a1ecdd-5f31-75fa-8782-789facb7078e".to_string(),
        }),
        Box::new(LibraryTreeRejection::SlotNotDue {
            request_id: "01a1ecdd-5f31-75fa-8782-789facb7078e".to_string(),
            age_days: 6,
        }),
    ]
}
