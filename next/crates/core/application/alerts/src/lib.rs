//! What angzarr's report callback tells that a person is to hear of, as one line for a log. Only what angzarr marks as an alert: an
//! event held with its alert (its few quick tries are spent), an event set aside as a dead letter, a handler suspended. A try that
//! failed, and a held event before its alert, are no line: there is one for each retry otherwise.
//!
//! A line names the handler, the stream and the code of what failed. A cause's args are never read: they may hold another party's
//! text (`ext_err_txt`), and an event's payload is never in a report at all.

use std::fmt;

use angzarr_embedded::angzarr_bus::{Outcome, Report as Told};
use angzarr_embedded::v1::Cover;
use angzarr_embedded_host::report::Report;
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
                    Outcome::DeadLettered => Some(Alert::SetAside {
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

/// What an App's `on_serve_report` is given: each alert, as its line, to `sink`. It is called on the handler's task and does not
/// block: `sink` is a line of a log and nothing else (no store, no hand-off to another handler).
pub fn listener(
    sink: impl Fn(&str) + Send + Sync + 'static,
) -> impl Fn(&Report<'_>) + Send + Sync + 'static {
    move |report| {
        if let Some(line) = line(report) {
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
