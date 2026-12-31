//! What angzarr's report callback tells that a person is to hear of, as one line for a log. Only what angzarr marks as an alert: an
//! event held with its alert (its few quick tries are spent), an event set aside as a dead letter, a handler suspended. A try that
//! failed, and a held event before its alert, are no line: there is one for each retry otherwise.
//!
//! A line names the handler, the stream and the code of what failed. A cause's args are never read: they may hold another party's
//! text (`ext_err_txt`), and an event's payload is never in a report at all.

use std::collections::{BTreeSet, VecDeque};
use std::fmt;
use std::sync::{Mutex, PoisonError};

use angzarr_embedded::angzarr_bus::{Outcome, Report as Told};
use angzarr_embedded::v1::Cover;
use angzarr_embedded_host::report::Report;
use angzarr_embedded_host::NotCaughtUp;
use coded_diagnostic::{code, Arg, Diagnostic};

/// What a report says that is to be heard.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Alert {
    /// An event is held, as what its handler needs is away, and the quick tries are spent (`Outcome::Held { alert: true }`).
    Held {
        handler: String,
        stream: String,
        code: String,
    },
    /// An event's tries are over and its dead letter is kept (`Outcome::DeadLettered`).
    SetAside {
        handler: String,
        stream: String,
        code: String,
    },
    /// A handler is handed nothing of any stream until it is resumed (`Report::Suspended`).
    Suspended { handler: String },
    /// A stream that a catch-up at the start left behind: its handler failed on it again, or is suspended (`outcome` is angzarr's name).
    Behind {
        handler: String,
        stream: String,
        outcome: String,
    },
    /// A handler that a catch-up at the start could not catch up at all, or not to the end.
    CatchUpFailed { handler: String, code: String },
}

impl Alert {
    /// The alert that `report` is, if it is one.
    pub fn of(report: &Report<'_>) -> Option<Alert> {
        // The cause is of angzarr's own `coded_diagnostic`, a version other than this program's: its code is read through its own trait.
        use angzarr_embedded::coded_diagnostic::Diagnostic as _;
        let Report::Served { report, .. } = report;
        match report {
            Told::Failed(failed) => {
                let (handler, stream, code) = (
                    failed.subscription.clone(),
                    stream_text(&failed.stream),
                    failed.cause.code().to_owned(),
                );
                match failed.outcome {
                    Outcome::Held { alert: true } => Some(Alert::Held {
                        handler,
                        stream,
                        code,
                    }),
                    Outcome::DeadLettered { .. } => Some(Alert::SetAside {
                        handler,
                        stream,
                        code,
                    }),
                    Outcome::Held { alert: false } | Outcome::Tried => None,
                }
            }
            Told::Suspended { subscription } => Some(Alert::Suspended {
                handler: (*subscription).to_owned(),
            }),
            // A connection that is down is made again by itself, and an event that waited has been handled: neither is a line of ours.
            // Nor does anybody see angzarr's own lines of them: ctxloom-next installs no tracing subscriber. angzarr is about to take
            // `Released` out.
            Told::Disconnected { .. } | Told::Released { .. } => None,
        }
    }

    /// One value of each, for the catalog test.
    #[cfg(test)]
    fn samples() -> Vec<Alert> {
        let (handler, stream, code) = (
            "policy-to-run".to_owned(),
            "run/5a8b1a36-8e0a-4b0e-9d1e-0a1b2c3d4e5f".to_owned(),
            "ANGZARR_REASON_HANDLER_UNAVAILABLE".to_owned(),
        );
        vec![
            Alert::Held {
                handler: handler.clone(),
                stream: stream.clone(),
                code: code.clone(),
            },
            Alert::SetAside {
                handler,
                stream,
                code,
            },
            Alert::Suspended {
                handler: "feeder".to_owned(),
            },
            Alert::Behind {
                handler: "policy-to-run".to_owned(),
                stream: "run/5a8b1a36-8e0a-4b0e-9d1e-0a1b2c3d4e5f".to_owned(),
                outcome: "CATCH_UP_OUTCOME_FAILED".to_owned(),
            },
            Alert::CatchUpFailed {
                handler: "feeder".to_owned(),
                code: "ANGZARR_REASON_COMPONENT_NOT_FOUND".to_owned(),
            },
        ]
    }
}

/// The stream as text: its domain, a slash, its root; what is missing is left out.
fn stream_text(cover: &Cover) -> String {
    let root = cover
        .root
        .as_ref()
        .map(|root| match uuid::Uuid::from_slice(&root.value) {
            Ok(id) => id.to_string(),
            Err(_) => root.value.iter().map(|b| format!("{b:02x}")).collect(),
        })
        .unwrap_or_default();
    format!("{}/{root}", cover.aggregate)
}

impl Diagnostic for Alert {
    fn code(&self) -> &str {
        match self {
            Self::Held { .. } => code!("held"),
            Self::SetAside { .. } => code!("set-aside"),
            Self::Suspended { .. } => code!("suspended"),
            Self::Behind { .. } => code!("behind"),
            Self::CatchUpFailed { .. } => code!("catch-up-failed"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Self::Held {
                handler,
                stream,
                code,
            }
            | Self::SetAside {
                handler,
                stream,
                code,
            } => vec![
                ("handler", handler.as_str().into()),
                ("stream", stream.as_str().into()),
                ("code", code.as_str().into()),
            ],
            Self::Suspended { handler } => vec![("handler", handler.as_str().into())],
            Self::Behind {
                handler,
                stream,
                outcome,
            } => vec![
                ("handler", handler.as_str().into()),
                ("stream", stream.as_str().into()),
                ("outcome", outcome.as_str().into()),
            ],
            Self::CatchUpFailed { handler, code } => vec![
                ("handler", handler.as_str().into()),
                ("code", code.as_str().into()),
            ],
        }
    }
}

impl fmt::Display for Alert {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

/// An alert in the words of the catalog.
struct Words<'a>(&'a Alert);

impl fmt::Display for Words<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::catalog::render(EN_US.1, self.0, f)
    }
}

/// The line for `report`, in en-US; none when it is no alert.
pub fn line(report: &Report<'_>) -> Option<String> {
    Alert::of(report).map(|alert| Words(&alert).to_string())
}

/// The lines for what a catch-up at the start left behind ([`NotCaughtUp`]): one for each stream of each handler that failed again or
/// is suspended, and one for each handler that could not be caught up. What came through is no line, and a cause's args are never read.
pub fn not_caught_up(left: &NotCaughtUp) -> Vec<String> {
    use angzarr_embedded::coded_diagnostic::Diagnostic as _;
    let behind = left.behind.iter().map(|(handler, stream)| Alert::Behind {
        handler: handler.clone(),
        stream: stream.cover.as_ref().map(stream_text).unwrap_or_default(),
        outcome: stream.outcome().as_str_name().to_owned(),
    });
    let failed = left
        .failed
        .iter()
        .map(|(handler, why)| Alert::CatchUpFailed {
            handler: handler.clone(),
            code: why.code().to_owned(),
        });
    behind
        .chain(failed)
        .map(|a| Words(&a).to_string())
        .collect()
}

/// How many events the listener remembers having told. [inferred]
const REMEMBERED: usize = 1024;

/// What was told: an event of a handler's stream, once. FIFO, so that it is bounded.
#[derive(Default)]
struct Remembered {
    keys: BTreeSet<String>,
    order: VecDeque<String>,
}

impl Remembered {
    /// Whether `key` is new, and so to be told; remembered from now, the oldest forgotten past [`REMEMBERED`].
    fn is_new(&mut self, key: String) -> bool {
        if !self.keys.insert(key.clone()) {
            return false;
        }
        self.order.push_back(key);
        if self.order.len() > REMEMBERED {
            if let Some(oldest) = self.order.pop_front() {
                self.keys.remove(&oldest);
            }
        }
        true
    }
}

/// What names the event that a report is of: handler, stream, sequence and what became of it; of a suspension, the handler.
fn key_of(report: &Report<'_>) -> String {
    let Report::Served { report, .. } = report;
    match report {
        Told::Failed(failed) => format!(
            "{}|{}|{:?}|{:?}",
            failed.subscription,
            stream_text(&failed.stream),
            failed.sequence,
            failed.outcome
        ),
        Told::Suspended { subscription } => format!("suspended|{subscription}"),
        Told::Disconnected { subscription, .. } => format!("disconnected|{subscription}"),
        Told::Released {
            subscription,
            stream,
            sequence,
        } => format!("released|{subscription}|{}|{sequence}", stream_text(stream)),
    }
}

/// What an App's `on_serve_report` is given: each alert, as its line, to `sink`. It is called on the handler's task and does not
/// block: `sink` is a line of a log and nothing else (no store, no hand-off to another handler).
///
/// `Released` (a held event was handled at last) and `Disconnected` are no line, and angzarr's own lines of them are seen by nobody,
/// as ctxloom-next installs no tracing subscriber.
///
/// angzarr raises the alert at each try of a held event once the quick ones are spent, and does not say when the event is handled at
/// last: so an event of a handler's stream is told once, at its first alert, and no more; a log that grows with the time a target is
/// away would be one that grows for ever. What the listener remembers is its own and private, at most [`REMEMBERED`] events, the
/// oldest forgotten first.
pub fn listener(
    sink: impl Fn(&str) + Send + Sync + 'static,
) -> impl Fn(&Report<'_>) + Send + Sync + 'static {
    let told = Mutex::new(Remembered::default());
    move |report| {
        let Some(line) = line(report) else { return };
        let new = told
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_new(key_of(report));
        if new {
            sink(&line);
        }
    }
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
