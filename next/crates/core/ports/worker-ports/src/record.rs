use std::fmt;

use coded_diagnostic::{Arg, Diagnostic};
use futures::future::BoxFuture;
use worker_rules::At;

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
    /// The person's own Esc at a terminal: the turn ended, and what it took is answered.
    Interrupted,
}

/// What the body saw. In the runner each becomes a fact on the run; a test reads them. A name is what the program calls a message by (a
/// child: its uuid; a terminal: the id in the tag of the prompt's text): the run compares it with its own ids.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Seen {
    AgentStarted {
        conversation: ConversationId,
        process: Process,
        /// The conversation that was to be resumed was gone or unreadable, and the program started with an empty one.
        empty: bool,
    },
    CouldNotStart {
        why: String,
    },
    /// A turn began, or (`joins`) a message was echoed into it. `prompt` is a terminal's id of the prompt.
    TurnStarted {
        names: Vec<String>,
        prompt: String,
        joins: bool,
    },
    /// A turn ended. At a terminal `prompt` says which; `during_execution` is a child's `error_during_execution`, which the run judges.
    TurnEnded {
        names: Vec<String>,
        prompt: String,
        how: TurnEnd,
        text: String,
        during_execution: bool,
    },
    LimitReached {
        until: Option<At>,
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
