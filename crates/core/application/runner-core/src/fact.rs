//! What the runner says and answers.

use std::time::Duration;

use run_ports::{ChildError, Exit, TurnOutcome};

/// The recorded order a daemon's command cites (a `TurnQueued`, a
/// `StopRequested`): the page of `stream` (`<domain>/<root>`) at `sequence`.
/// The runner acts on each cause at most once.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cause {
    pub stream: String,
    pub sequence: u64,
}

/// How a message reaches the engine's turn: the shared vocabulary
/// (`ctxloom.type.v1.Delivery`), never a copy of its own.
pub use sessions::Delivery;

/// One input for the engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    pub text: String,
    pub delivery: Delivery,
}

/// What the runner sends up its link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Up {
    Fact(Fact),
    /// Every fact held through an outage has been sent.
    Flushed,
}

/// A fact the runner is the authority for (design 4.2 A).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fact {
    /// The engine is up.
    RunnerStarted {
        pid: u32,
    },
    /// The engine would not start.
    LaunchFailed {
        error: ChildError,
    },
    /// The engine named its own conversation.
    EngineSessionBound {
        native_id: String,
    },
    /// The engine's conversation was cleared; it goes on under `native_id`.
    ConversationCleared {
        native_id: Option<String>,
    },
    /// Messages of `cause` were given to the engine: each one is its own
    /// record, a turn fed in part recorded in part.
    TurnFed {
        cause: Cause,
        message_ids: Vec<String>,
    },
    /// Messages of `cause` the engine only held, still held when it exited
    /// (a restart keeps its conversation, not its queue): never handed over, so
    /// the run owes them again as a new delivery.
    HeldLost {
        cause: Cause,
        message_ids: Vec<String>,
        /// Which engine exit lost them (0 for the first): the record's key
        /// carries it, so a second exit holding the same message is a loss of
        /// its own and not a DUPLICATE of the first.
        ordinal: u32,
    },
    TurnStarted {
        message_ids: Vec<String>,
    },
    TurnEnded {
        message_ids: Vec<String>,
        outcome: TurnOutcome,
    },
    /// The clear `clear_id` is about to be handed to the engine: recorded
    /// before it is, so a clear the record does not hold never reached it.
    ClearHanded {
        clear_id: String,
    },
    /// The engine ended, for good.
    RunExited {
        exit: Exit,
        /// The start of the engine's stderr, its last words; empty when it said none.
        detail: String,
    },
    /// The engine crashed and was started again, the `k`th time in the
    /// policy's window, resuming `native_id`.
    AgentRestarted {
        k: u32,
        exit: Exit,
        pid: u32,
        native_id: Option<String>,
    },
    /// The engine crashed with its restart budget spent.
    AgentCrashLoop {
        k: u32,
        window: Duration,
    },
    /// The engine was told the daemon is gone and how long it has.
    GraceWarned,
    /// The engine reported it is ready to die.
    ReadyToDie,
    AgentKilled {
        why: Killed,
    },
}

/// Why the runner killed its engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Killed {
    GraceEnded,
}

/// How the engine took a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Queued {
    /// Handed to the engine: it is the turn, or joined to the one in flight.
    Written,
    /// Held behind the turn in flight: not fed yet, and recorded fed by the
    /// engine's own turn start.
    Held,
    /// The turn in flight was asked to stop; this message is the next turn.
    Interrupting,
    /// Taken before: nothing was fed again.
    Already,
}

/// The answer to a feed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Took {
    Queued(Queued),
    /// No engine is running to take it.
    NoEngine,
    /// It did not reach the engine, for `why` (a diagnostic's code): the
    /// engine refused it, or an earlier message of its turn was refused and
    /// it waits behind that one. The daemon sends it again.
    Refused {
        why: String,
    },
}

/// The answer to a close or a stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applied {
    Done,
    /// Its cause was applied before, or the engine has ended: nothing done.
    NotApplicable,
}
