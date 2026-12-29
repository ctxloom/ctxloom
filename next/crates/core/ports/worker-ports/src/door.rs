use std::fmt;

use coded_diagnostic::{Arg, Diagnostic};
use futures::future::BoxFuture;
use worker_rules::{MessageId, Way};

use crate::ids::{failure, CallId, WorkerName};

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
        to: WorkerName,
        text: String,
        way: Way,
    },
    ListWorkers,
    /// Stop a child of the caller's. Whether it is the caller's own is the daemon's to judge, and a refusal comes as `ToolAnswer::Refused`.
    StopChild {
        worker: WorkerName,
    },
    /// Clear a child's conversation, under the same judgement: its turn that runs is not cut.
    ClearChild {
        worker: WorkerName,
    },
    /// Close a child of the caller's, under the same judgement.
    CloseChild {
        worker: WorkerName,
        /// Close the child's own children first, and theirs before them, the deepest first.
        with_children: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerInfo {
    pub name: WorkerName,
    pub role: String,
    pub orchestrator: String,
    pub state: String,
}

/// A worktree that a close left where it was, for the agent that closed the worker: where, which small ignored files keep it (none when
/// it is unsaved work), and why git could not remove it when that is the reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptTree {
    pub worker: WorkerName,
    pub folder: String,
    pub ignored: Vec<String>,
    pub not_removed_why: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolAnswer {
    Launched {
        worker: WorkerName,
        /// What the orchestrator is told of how the child was opened, one thing to a line.
        notes: Vec<String>,
    },
    Sent {
        message: MessageId,
    },
    Workers(Vec<WorkerInfo>),
    Stopped {
        worker: WorkerName,
    },
    /// `children` are the workers that were closed first, the deepest first; `kept` the worktrees that were left where they are.
    Closed {
        worker: WorkerName,
        children: Vec<WorkerName>,
        kept: Vec<KeptTree>,
    },
    Cleared {
        worker: WorkerName,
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

/// The runners' door of the daemon, as the daemon's own parts see it: a run's key is made for its runner to read, and ended with the run.
/// Both are repeated without harm: a key that was made is not made again, and one that is gone is gone.
pub trait RunDoor: Send + Sync {
    /// The key of `run`, a run of `worker`, exists, and is where its runner reads it. A runner that starts before this has been done
    /// finds nothing, and asks again.
    fn ensure_key(&self, worker: &str, run: &str) -> Result<(), DoorError>;
    /// The run's key ends: it opens nothing from the next call, and its record is gone.
    fn revoke(&self, run: &str);
}
