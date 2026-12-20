//! The port an agent's LLM is fed through (owner rulings 2026-12-04 and
//! 2026-12-05, rule 6): every method that reaches an LLM takes a
//! [`Recorded`], and what it carries and refuses with is here too, so the
//! crate that gates rule 6 holds the whole of it.

use std::fmt;

use coded_diagnostic::{code, Arg, Diagnostic};

use crate::Recorded;

/// How a message reaches a child (D12: one message type, with a delivery).
/// The same delivery means the same outcome on every engine (D20); an engine
/// that cannot honour one refuses it, never weakens it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageDelivery {
    /// Start a turn when the child is idle; one that arrives mid-turn waits
    /// for the turn in flight to end.
    Wake,
    /// Join the turn in flight without cutting it: read once the running tool
    /// calls finish, inside that turn; if the turn ends first it starts the
    /// next. To an idle child it is a wake.
    Steer,
    /// End the turn in flight at its next point without an error (a running
    /// tool finishes), then start a turn on this message. To an idle child it
    /// is a wake.
    Urgent,
    /// Cut the turn in flight now (its running tools are killed), then start
    /// a turn on this message. To an idle child it is a wake.
    Interrupt,
}

impl MessageDelivery {
    /// The delivery's name, as the surfaces spell it.
    pub fn name(self) -> &'static str {
        match self {
            MessageDelivery::Wake => "wake",
            MessageDelivery::Steer => "steer",
            MessageDelivery::Urgent => "urgent",
            MessageDelivery::Interrupt => "interrupt",
        }
    }
}

/// One message to a child: its id (the key its turn is known by) and its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChildMessage {
    pub id: String,
    pub text: String,
}

impl ChildMessage {
    pub fn new(id: impl Into<String>, text: impl Into<String>) -> ChildMessage {
        ChildMessage {
            id: id.into(),
            text: text.into(),
        }
    }
}

/// What became of a message sent to a child.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Queued {
    /// Handed to the engine: its turn starts now.
    Written,
    /// Held by the adapter: it goes with a later turn, or when
    /// the turn in flight ends (a wake, or anything behind a clear).
    Held,
    /// The turn in flight was asked to stop; this message is the next turn.
    Interrupting,
    /// The conversation already took a message of this id: nothing is queued
    /// (a feed resent after a partial one, rule 6).
    Already,
}

/// Why an input did not reach an agent's LLM. Its codes are this crate's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeedError {
    /// The child was ended, or its engine exited: it takes nothing more.
    Closed,
    /// Writing to the engine, or stopping it, failed.
    Io { ext_err_txt: String },
    /// A delivery the engine does not declare reached it: the send lowers a
    /// delivery to one the engine takes first (`sessions::degraded`), so this
    /// is a defect upstream; the adapter does not guess a kind for it.
    DeliveryUnsupported { delivery: &'static str },
    /// The runner hosting the child of `run` is not attached to this daemon:
    /// nothing was sent.
    RunnerDetached { run: String },
    /// The runner hosting the child of `run` has not read what it was sent
    /// before: nothing more was sent.
    RunnerBacklogged { run: String },
}

impl fmt::Display for FeedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for FeedError {
    fn code(&self) -> &str {
        match self {
            FeedError::Closed => code!("closed"),
            FeedError::Io { .. } => code!("io"),
            FeedError::DeliveryUnsupported { .. } => code!("delivery-unsupported"),
            FeedError::RunnerDetached { .. } => code!("runner-detached"),
            FeedError::RunnerBacklogged { .. } => code!("runner-backlogged"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            FeedError::Closed => Vec::new(),
            FeedError::Io { ext_err_txt } => vec![("ext_err_txt", ext_err_txt.as_str().into())],
            FeedError::DeliveryUnsupported { delivery } => vec![("delivery", (*delivery).into())],
            FeedError::RunnerDetached { run } | FeedError::RunnerBacklogged { run } => {
                vec![("run", run.as_str().into())]
            }
        }
    }
}

/// The recorded page an input acts on (design 3.2, 3.5): the stream it is on
/// and its sequence there. A host that keeps the causes it has acted on (a
/// runner) does nothing for one cited again.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Cause {
    /// The stream, as `<domain>/<root>`.
    pub stream: String,
    pub sequence: u64,
}

impl Cause {
    /// The page `sequence` of the stream of `domain` rooted at `root` (its
    /// UUID text).
    pub fn on(domain: &str, root: &str, sequence: u64) -> Cause {
        Cause {
            stream: format!("{domain}/{root}"),
            sequence,
        }
    }
}

/// What a fed message answers to: the page that recorded it, and the turn
/// its messages were queued as, which is that page's own (`TurnQueued`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Queueing {
    pub cause: Cause,
    pub turn: u64,
}

/// A clear handed to a child: its id, and the `ClearHanded` page that
/// recorded it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clearing {
    pub clear_id: String,
    pub cause: Cause,
}

/// A send that did not reach the child: why, and the token it did not spend,
/// handed back so a retry (the next round's feed) still holds the right.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "an Unsent holds the unspent right to feed"]
pub struct Unsent {
    pub error: FeedError,
    pub recorded: Recorded,
}

/// What an agent's LLM is fed through: a hosted child's conversation, a
/// terminal session's messaging socket, an engine's hook context. A medium
/// implements the inputs it takes; the rest refuse.
pub trait AgentFeed: Send + Sync {
    /// Send `message` into the child's conversation with `delivery`, as its
    /// `queueing` recorded it (its turn's queueing). A send that
    /// fails hands the token back ([`Unsent`]).
    fn send(
        &self,
        recorded: Recorded,
        queueing: &Queueing,
        message: ChildMessage,
        delivery: MessageDelivery,
    ) -> Result<Queued, Unsent> {
        let _ = (queueing, message, delivery);
        Err(Unsent {
            error: FeedError::Closed,
            recorded,
        })
    }

    /// Clear the child's conversation, the clear `clearing` names: now when
    /// idle, else after the turn in flight and whatever waits for it.
    fn clear(&self, recorded: Recorded, clearing: &Clearing) -> Result<Queued, FeedError> {
        let _ = (recorded, clearing);
        Err(FeedError::Closed)
    }

    /// Post a wake `line` where the engine takes input from outside (claude's
    /// messaging socket) as `delivery`: the engine places it in a running turn
    /// as the kind says. A failure is said, never a token.
    fn post_wake(
        &self,
        recorded: Recorded,
        delivery: MessageDelivery,
        line: &str,
    ) -> Result<(), String> {
        let _ = (recorded, delivery, line);
        Err("this feed posts no wake".to_string())
    }

    /// What the feed sent whose delivery it cannot confirm, each once, taken
    /// as it is asked: a request that may have reached the engine and then
    /// failed. Rule 6 (at most once) makes such a post counted as made, never
    /// sent again, so what it cannot vouch for is said instead.
    fn unconfirmed(&self) -> Vec<Box<dyn Diagnostic>> {
        Vec::new()
    }

    /// Whether the engine can carry a context at its native hook `hook`. A
    /// question, not a feed: it takes no token, so a session that cannot be
    /// handed it here stays owed with nothing recorded.
    fn carries_context(&self, hook: &str) -> bool {
        let _ = hook;
        false
    }

    /// `context` as the engine hands it at `hook`: the text the hook's answer
    /// carries into the LLM. None where it does not [carry](Self::carries_context)
    /// it.
    fn hand_context(&self, recorded: Recorded, hook: &str, context: &str) -> Option<String> {
        let _ = (recorded, hook, context);
        None
    }
}

/// A medium that feeds nothing: every method is the trait's refusal.
pub struct NoFeed;

impl AgentFeed for NoFeed {}

#[cfg(test)]
#[path = "feed.test.rs"]
mod tests;
