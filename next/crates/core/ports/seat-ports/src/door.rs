use std::fmt;

use coded_diagnostic::{Arg, Diagnostic};
use futures::future::BoxFuture;
use seat_rules::{MessageId, Way};

use crate::ids::{failure, CallId, SeatName};

/// One of ctxloom's tools, as the agent called it. There is no "from": the runner says who sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tool {
    LaunchChild {
        role: String,
        task: String,
        /// Empty: the caller's folder.
        directory: String,
    },
    SendMessage {
        to: SeatName,
        text: String,
        way: Way,
    },
    ListSeats,
    /// Stop a child of the caller's. Whether it is the caller's own is the daemon's to judge, and a refusal comes as `ToolAnswer::Refused`.
    StopChild {
        seat: SeatName,
    },
    /// Clear a child's conversation, under the same judgement: its turn that runs is not cut.
    ClearChild {
        seat: SeatName,
    },
    /// Close a child of the caller's, under the same judgement.
    CloseChild {
        seat: SeatName,
        /// Close the child's own children first, and theirs before them, the deepest first.
        with_children: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeatInfo {
    pub name: SeatName,
    pub role: String,
    pub orchestrator: String,
    pub state: String,
}

/// A worktree that a close left where it was, for the agent that closed the seat: where, which small ignored files keep it (none when
/// it is unsaved work), and why git could not remove it when that is the reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptTree {
    pub seat: SeatName,
    pub folder: String,
    pub ignored: Vec<String>,
    pub not_removed_why: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolAnswer {
    Launched {
        seat: SeatName,
    },
    Sent {
        message: MessageId,
    },
    Seats(Vec<SeatInfo>),
    Stopped {
        seat: SeatName,
    },
    /// `children` are the seats that were closed first, the deepest first; `kept` the worktrees that were left where they are.
    Closed {
        seat: SeatName,
        children: Vec<SeatName>,
        kept: Vec<KeptTree>,
    },
    Cleared {
        seat: SeatName,
        /// The run had not taken the clear when the wait for it ended: it is recorded and will be carried out, not yet confirmed.
        waits: bool,
    },
    Refused {
        why: String,
        what_to_do: String,
    },
}

/// What a person (or the setting) answered to a request for permission.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AskAnswer {
    /// `input` is what the program may run (it may be changed); `option` is the program's own option, as chosen.
    Allowed {
        input: Vec<u8>,
        option: String,
    },
    Denied {
        why: String,
    },
}

failure!(
    /// The door could not be answered now; the agent's call is the same call when it repeats.
    DoorError,
    "door-failed"
);

/// The answers of the door that the runner cannot give alone. Each call carries the client's `CallId`, and a call repeated under one is the same call.
pub trait DoorKeeper: Send + Sync {
    /// A hook's report: the event name and the program's own words; the answer is what the hook prints.
    fn report(
        &self,
        call: CallId,
        event: String,
        input: Vec<u8>,
    ) -> BoxFuture<'_, Result<Vec<u8>, DoorError>>;
    /// Answers when somebody answered, or the time is over.
    fn ask(
        &self,
        call: CallId,
        tool: String,
        input: Vec<u8>,
        options: Vec<String>,
    ) -> BoxFuture<'_, Result<AskAnswer, DoorError>>;
    fn tool(&self, call: CallId, tool: Tool) -> BoxFuture<'_, Result<ToolAnswer, DoorError>>;
}
