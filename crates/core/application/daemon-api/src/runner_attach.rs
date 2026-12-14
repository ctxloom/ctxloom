//! What the daemon says when a runner's control or Turn stream, or the
//! daemon's own send to one, goes wrong (design 3.2, 3.3). Each is a refusal
//! of the stream, not a record: nothing here is a fact.

use std::fmt;
use std::future::Future;
use std::pin::Pin;

use coded_diagnostic::{code, Arg, Diagnostic};

macro_rules! runner_error {
    ($(#[$doc:meta])* $name:ident, $code:literal) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq)]
        pub struct $name {
            /// The run (UUID text) the runner holds.
            pub run: String,
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                coded_diagnostic::display(self, f)
            }
        }

        impl std::error::Error for $name {}

        impl Diagnostic for $name {
            fn code(&self) -> &str {
                code!($code)
            }

            fn args(&self) -> Vec<(&str, Arg)> {
                vec![("run", self.run.as_str().into())]
            }
        }
    };
}

runner_error!(
    /// A runner's control stream opened without a `Hello` as its first
    /// message.
    HelloMissing,
    "runner-hello-missing"
);
runner_error!(
    /// A message was sent to a runner that is not attached to this daemon.
    NotAttached,
    "runner-not-attached"
);
runner_error!(
    /// A runner's control stream holds more unread messages than it may: the
    /// daemon does not wait for it.
    Backlogged,
    "runner-backlogged"
);

runner_error!(
    /// A runner's Turn stream opened without an `Open` as its first message.
    OpenMissing,
    "runner-open-missing"
);

runner_error!(
    /// A runner's `Record` named none of its own streams to record on.
    StreamMissing,
    "runner-stream-missing"
);

runner_error!(
    /// A runner's `Record` carried no fact, or its `Send` no command.
    WriteEmpty,
    "runner-write-empty"
);

/// A runner's `Send` named a session or a command id that is not UUID text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdMalformed {
    /// The run (UUID text) the runner holds.
    pub run: String,
    /// The request's field: `session` or `command_id`.
    pub field: String,
    pub value: String,
}

impl fmt::Display for IdMalformed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for IdMalformed {}

impl Diagnostic for IdMalformed {
    fn code(&self) -> &str {
        code!("runner-id-malformed")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![
            ("run", self.run.as_str().into()),
            ("field", self.field.as_str().into()),
            ("value", self.value.as_str().into()),
        ]
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn samples() -> Vec<Box<dyn Diagnostic>> {
    let run = "5f0c7a52-1111-5111-8111-000000000001".to_string();
    vec![
        Box::new(HelloMissing { run: run.clone() }),
        Box::new(NotAttached { run: run.clone() }),
        Box::new(Backlogged { run: run.clone() }),
        Box::new(OpenMissing { run: run.clone() }),
        Box::new(StreamMissing { run: run.clone() }),
        Box::new(WriteEmpty { run: run.clone() }),
        Box::new(IdMalformed {
            run,
            field: "session".to_string(),
            value: "not-a-uuid".to_string(),
        }),
    ]
}

/// A boxed future, as a port of this layer returns one.
pub type Pending<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// One thing a terminal run's client is owed, with the sequence of the run
/// event that owes it: what the runner service sends it, and what it answers
/// keyed by that sequence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Due {
    /// A queued turn, not yet fed: the messages to post, the session they are
    /// addressed to and the turn's delivery (a `ctxloom.type.v1.Delivery`).
    Turn {
        sequence: u64,
        session: String,
        message_ids: Vec<String>,
        delivery: i32,
        /// How many times the engine refused it: the key of its next refusal.
        attempts: u32,
    },
    /// Messages joined to the turn in flight (a steer), not yet fed: the
    /// turn they ride (the sequence of its `TurnQueued`), their session and
    /// ids. Fed like a turn of their own, as a steer.
    Join {
        sequence: u64,
        turn: u64,
        session: String,
        message_ids: Vec<String>,
        /// How many times the engine refused it: the key of its next refusal.
        attempts: u32,
    },
    /// The turn in flight is asked to be cut: the turn (the sequence of its
    /// `TurnQueued`).
    Interrupt { sequence: u64, turn: u64 },
    /// A clear of the engine's conversation, handed once, in order with the
    /// turns: the session whose conversation it clears.
    Clear {
        sequence: u64,
        clear_id: String,
        session: String,
    },
    /// A stop the run was asked for.
    Stop { sequence: u64 },
    /// The run's end.
    End { sequence: u64 },
}

impl Due {
    /// The sequence of the run event that owes this.
    pub fn sequence(&self) -> u64 {
        match self {
            Due::Turn { sequence, .. }
            | Due::Join { sequence, .. }
            | Due::Interrupt { sequence, .. }
            | Due::Clear { sequence, .. }
            | Due::Stop { sequence }
            | Due::End { sequence } => *sequence,
        }
    }
}

/// What a run owes its client, read from the run feed projection. The
/// runner service reads it and acts on nothing it did not read: a refold
/// that lists what the client answered is answered with a duplicate, not
/// a second act.
pub trait RunOwed: Send + Sync {
    /// What the run `run` (UUID text) owes its client after `after` (0: the
    /// client handled none), oldest first; none when the run is not seen,
    /// which the runner service leaves to its other paths.
    fn owed<'a>(&'a self, run: &'a str, after: u64) -> Pending<'a, Option<Vec<Due>>>;

    /// The projection's position, read BEFORE a read of it, so a change
    /// between the read and the wait is not lost.
    fn position(&self) -> u64;

    /// Resolves, with the new position, once the projection moved past
    /// `since`.
    fn changed(&self, since: u64) -> Pending<'_, u64>;
}

/// The text of a message a queued turn names, which the run feed does not
/// carry: asked of the session's messages.
pub trait MessageTexts: Send + Sync {
    /// The text of `message_id` addressed to `session`; none when it is not
    /// known (it is then not fed).
    fn text<'a>(&'a self, session: &'a str, message_id: &'a str) -> Pending<'a, Option<String>>;
}

/// The run feed projection as the runner service reads it: each read takes
/// the model's lock on the blocking side, as every held read model is read
/// from a task.
impl RunOwed for run_feed::RunFeed {
    fn owed<'a>(&'a self, run: &'a str, after: u64) -> Pending<'a, Option<Vec<Due>>> {
        let run = run.to_string();
        Box::pin(async move {
            self.read_off_worker(move |feed| dues(feed, &run, after))
                .await
        })
    }

    fn position(&self) -> u64 {
        run_feed::RunFeed::position(self)
    }

    fn changed(&self, since: u64) -> Pending<'_, u64> {
        Box::pin(run_feed::RunFeed::changed(self, since))
    }
}

/// The wire number of the delivery a turn carries: the wire enum's own, which
/// the runs domain's enum does not share.
fn wire_delivery(delivery: ::runs::TurnDelivery) -> i32 {
    use daemon_proto::ctxloom::r#type::v1::Delivery as Wire;
    match delivery {
        ::runs::TurnDelivery::Wake => Wire::Wake,
        ::runs::TurnDelivery::Steer => Wire::Steer,
        ::runs::TurnDelivery::Interrupt => Wire::Interrupt,
        ::runs::TurnDelivery::Urgent => Wire::Urgent,
    }
    .into()
}

/// `feed`'s answer for `run`: the owed items after `after` as [`Due`]s; none
/// for a run not seen.
///
/// An item past `after`, and a turn or steer the engine refused wherever it stands, is listed.
///
/// A terminal run's items are all announced: its client reads them as they
/// come. A driven run's turns are gated one at a time and in order: nothing
/// past the oldest turn or steer still owed is announced until that one is fed
/// (an interrupt cut rides the turn that asked it, so it is never before it).
/// A driven run's stop and end are not announced here: the daemon's own
/// closing paths carry them.
pub fn dues(feed: &run_feed::Feed, run: &str, after: u64) -> Option<Vec<Due>> {
    let root = uuid::Uuid::parse_str(run).ok()?;
    let root = angzarr_embedded::v1::Uuid::from_bytes(*root.as_bytes());
    let terminal = feed.face(&root)? == ::runs::Face::Terminal;
    let all = feed.owed(&root, 0);
    let head = (!terminal)
        .then(|| {
            all.iter()
                .find(|owed| {
                    matches!(
                        owed.item,
                        run_feed::Owing::Turn(_)
                            | run_feed::Owing::Join(_)
                            | run_feed::Owing::Clear(_)
                    )
                })
                .map(|owed| owed.sequence)
        })
        .flatten();
    Some(
        all.into_iter()
            .filter(|owed| {
                // A turn or steer the engine refused is owed again whatever the client's
                // resume point says: the client moved its hold before the post, and the run's own
                // record (FeedRefused, not fed since) is what says it was not told.
                (owed.sequence > after || owed.attempts > 0)
                    && !owed.held
                    && (terminal
                        || (head.is_none_or(|head| owed.sequence <= head)
                            && !matches!(
                                owed.item,
                                run_feed::Owing::Stop(_) | run_feed::Owing::End(_)
                            )))
            })
            .map(|owed| match owed.item {
                run_feed::Owing::Turn(turn) => Due::Turn {
                    sequence: owed.sequence,
                    session: turn.session,
                    message_ids: turn.message_ids,
                    delivery: wire_delivery(turn.delivery),
                    attempts: owed.attempts,
                },
                run_feed::Owing::Join(join) => Due::Join {
                    sequence: owed.sequence,
                    turn: join.turn,
                    session: join.session,
                    message_ids: join.message_ids,
                    attempts: owed.attempts,
                },
                run_feed::Owing::Interrupt(cut) => Due::Interrupt {
                    sequence: owed.sequence,
                    turn: cut.turn,
                },
                run_feed::Owing::Clear(clear) => Due::Clear {
                    sequence: owed.sequence,
                    clear_id: clear.clear_id,
                    session: clear.session,
                },
                run_feed::Owing::Stop(_) => Due::Stop {
                    sequence: owed.sequence,
                },
                run_feed::Owing::End(_) => Due::End {
                    sequence: owed.sequence,
                },
            })
            .collect(),
    )
}

#[cfg(test)]
#[path = "runner_attach.test.rs"]
mod tests;
