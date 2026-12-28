use std::fmt;

use coded_diagnostic::{Arg, Diagnostic};
use futures::future::BoxFuture;
use worker_rules::{At, MessageId};

use crate::ids::{failure, ConversationId, Process};

/// How a turn ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TurnEnd {
    Answered,
    Failed(String),
    /// Cut on purpose (an interrupt or an urgent message, or a stop): not a failure of the program.
    Cut,
    /// The provider's usage limit ended it; the messages of the turn are not answered and are not failed. When it lifts
    /// is [`Seen::LimitReached`]'s.
    Limit,
}

/// What the body saw. In the runner each becomes a fact on the run; a test reads them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seen {
    AgentStarted {
        conversation: ConversationId,
        process: Process,
    },
    CouldNotStart {
        why: String,
    },
    TurnStarted {
        messages: Vec<MessageId>,
    },
    /// A piece of what the agent writes in the turn that runs, as far as its program shows it.
    Wrote {
        text: String,
    },
    TurnEnded {
        messages: Vec<MessageId>,
        how: TurnEnd,
        text: String,
    },
    /// Told just before the `TurnEnded` that it is of: a turn of the program's own goes on for the messages that the end did not name.
    TurnGoesOn,
    MessageRefused {
        message: MessageId,
        why: String,
    },
    LimitReached {
        until: Option<At>,
        waits_by_itself: bool,
    },
    AgentExited {
        code: Option<i32>,
        signal: Option<i32>,
        detail: String,
    },
}

failure!(
    /// What the body saw could not be put on record.
    RecordError,
    "record-failed"
);

pub trait RunRecord: Send + Sync {
    fn tell(&self, seen: Seen) -> BoxFuture<'_, Result<(), RecordError>>;
}
