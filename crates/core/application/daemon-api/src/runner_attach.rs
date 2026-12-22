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
    /// addressed to and the turn's delivery (a `ctxloom.type.v1.Delivery`: the
    /// kind the hand was sent as, which the engine's adapter applies; a steer
    /// and an interrupt are turns like any other).
    Turn {
        sequence: u64,
        session: String,
        message_ids: Vec<String>,
        delivery: i32,
        /// How many times the engine refused it: the key of its next refusal.
        attempts: u32,
        /// It re-sends messages whose earlier turn started and was lost: the text fed says so.
        retry: bool,
    },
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
            | Due::Clear { sequence, .. }
            | Due::Stop { sequence }
            | Due::End { sequence } => *sequence,
        }
    }
}

/// What a run owes its client, read from the delivery projection. The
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
    /// The text of `message_id` addressed to `session`, made for a `retry` of a turn lost partway
    /// when it is one; none when it is not known (it is then not fed).
    fn text<'a>(
        &'a self,
        session: &'a str,
        message_id: &'a str,
        retry: bool,
    ) -> Pending<'a, Option<String>>;
}

/// The delivery model as the runner service reads it: each read takes
/// the model's lock on the blocking side, as every held read model is read
/// from a task. Its wake is the delivery rows': the position moves when a run's queue changed
/// or a message became readable, not for every event of every stream.
impl RunOwed for delivery::DeliveryModel {
    fn owed<'a>(&'a self, run: &'a str, after: u64) -> Pending<'a, Option<Vec<Due>>> {
        let run = run.to_string();
        Box::pin(async move {
            self.read_off_worker(move |delivery| dues(delivery, &run, after))
                .await
        })
    }

    fn position(&self) -> u64 {
        delivery::DeliveryModel::revision_position(self)
    }

    fn changed(&self, since: u64) -> Pending<'_, u64> {
        Box::pin(delivery::DeliveryModel::revised(self, since))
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
/// An item past `after`, and a turn the engine refused wherever it stands, is listed.
///
/// A terminal run's items are all announced: its client reads them as they
/// come. A driven run's turns are gated one at a time and in order: nothing
/// past the oldest turn or steer still owed is announced until that one is fed
/// (an interrupt cut rides the turn that asked it, so it is never before it).
/// A wake is announced only as the turn in flight (the oldest turn still open): behind
/// one the engine took it would only be held in the engine's own queue, recorded fed
/// though the engine never read it, and lost with the runner. A steer, an urgent and an
/// interrupt act on the turn in flight, so they are announced behind it.
/// A turn naming a message the model has not folded yet (its session's stream is folded in no
/// order with the run's) is withheld with every turn and clear behind it: a turn is announced once
/// to a client, and one opened before its text can be read would be fed nothing and stall. The
/// message's own fold wakes who waits on the model, and the turn is listed then.
/// A driven run's stop and end are not announced here: the daemon's own
/// closing paths carry them.
pub fn dues(feed: &delivery::Deliveries, run: &str, after: u64) -> Option<Vec<Due>> {
    let root = uuid::Uuid::parse_str(run).ok()?;
    let root = angzarr_embedded::v1::Uuid::from_bytes(*root.as_bytes());
    let terminal = feed.face(&root)? == ::runs::Face::Terminal;
    let all = feed.owed(&root, 0);
    let in_flight = feed.in_flight(&root);
    let unread = all.iter().find_map(|owed| match &owed.item {
        delivery::Owing::Turn(turn) => turn
            .message_ids
            .iter()
            .any(|id| !feed.has_sent(&turn.session, id))
            .then_some(owed.sequence),
        _ => None,
    });
    let head = (!terminal)
        .then(|| {
            all.iter()
                .find(|owed| {
                    matches!(
                        owed.item,
                        delivery::Owing::Turn(_) | delivery::Owing::Clear(_)
                    )
                })
                .map(|owed| owed.sequence)
        })
        .flatten();
    Some(
        all.into_iter()
            .filter(|owed| {
                // A turn the engine refused is owed again whatever the client's
                // resume point says: the client moved its hold before the post, and the run's own
                // record (FeedRefused, not fed since) is what says it was not told.
                (owed.sequence > after || owed.attempts > 0)
                    && !owed.held
                    && (unread.is_none_or(|unread| owed.sequence < unread)
                        || matches!(
                            owed.item,
                            delivery::Owing::Stop(_) | delivery::Owing::End(_)
                        ))
                    && (terminal
                        || (head.is_none_or(|head| owed.sequence <= head)
                            && !matches!(
                                owed.item,
                                delivery::Owing::Stop(_) | delivery::Owing::End(_)
                            )
                            && !is_wake_behind(&owed.item, owed.sequence, in_flight)))
            })
            .map(|owed| match owed.item {
                delivery::Owing::Turn(turn) => Due::Turn {
                    sequence: owed.sequence,
                    session: turn.session,
                    message_ids: turn.message_ids,
                    delivery: wire_delivery(turn.delivery),
                    attempts: owed.attempts,
                    retry: turn.retry,
                },
                delivery::Owing::Clear(clear) => Due::Clear {
                    sequence: owed.sequence,
                    clear_id: clear.clear_id,
                    session: clear.session,
                },
                delivery::Owing::Stop(_) => Due::Stop {
                    sequence: owed.sequence,
                },
                delivery::Owing::End(_) => Due::End {
                    sequence: owed.sequence,
                },
            })
            .collect(),
    )
}

/// Whether `item` is a wake queued behind the turn in flight `in_flight`.
fn is_wake_behind(item: &delivery::Owing, sequence: u64, in_flight: Option<u64>) -> bool {
    matches!(item, delivery::Owing::Turn(turn) if turn.delivery == ::runs::TurnDelivery::Wake)
        && in_flight.is_some_and(|open| open != sequence)
}

#[cfg(test)]
#[path = "runner_attach.test.rs"]
mod tests;
