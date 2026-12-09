//! What the runner says and answers.

use std::time::Duration;

use run_ports::{ChildError, Exit, TurnOutcome};

/// The recorded order a daemon's command cites (a `TurnQueued`, a
/// `StopRequested`): the runner acts on each cause at most once.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cause(pub String);

/// One input for the engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    pub text: String,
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
    /// The messages of `cause` were given to the engine.
    TurnFed {
        cause: Cause,
        message_ids: Vec<String>,
    },
    TurnStarted {
        message_ids: Vec<String>,
    },
    TurnEnded {
        message_ids: Vec<String>,
        outcome: TurnOutcome,
    },
    /// The engine ended, for good.
    RunExited {
        exit: Exit,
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

/// The answer to a feed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Took {
    Fed,
    /// Its cause was fed before: nothing reached the engine.
    Already,
    /// No engine is running to take it.
    NoEngine,
}

/// The answer to a close or a stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Applied {
    Done,
    /// Its cause was applied before, or the engine has ended: nothing done.
    NotApplicable,
}
