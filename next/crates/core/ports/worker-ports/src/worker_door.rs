//! What the person's door asks of the daemon for the workers of the new core: the commands of the page's `worker`, from the person.

use std::path::PathBuf;

use futures::future::BoxFuture;

use crate::CallId;

/// One command of the person.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerCall {
    /// A worker that she types into: ctxloom names it; it has her directory, and rests until a resume.
    Open {
        role: String,
        title: String,
        directory: PathBuf,
        may_miss: bool,
    },
    /// `ctxloom run ROLE`: a worker that she types into is opened and resumed in one command, so that nothing stands between the two.
    Run {
        role: String,
        title: String,
        directory: PathBuf,
        may_miss: bool,
    },
    Resume {
        worker: String,
        may_miss: bool,
    },
    /// `way` is `wake`, `steer`, `urgent` or `interrupt`; empty is `wake`.
    Send {
        worker: String,
        text: String,
        way: String,
    },
    Stop {
        worker: String,
    },
    Clear {
        worker: String,
    },
    Close {
        worker: String,
        with_children: bool,
    },
    SetStoreAside {
        worker: String,
    },
}

/// What came of it: the worker, and the names of what it recorded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerDone {
    pub worker: String,
    pub recorded: Vec<String>,
    /// For a start whose runner is the person's own command: the run that she is to serve.
    pub run: Option<RunPlace>,
}

/// The run that the person's own command serves: its session and name, the record of its door (which holds the key; the key is in no
/// message), and what the role brings that is held back or not given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunPlace {
    pub session: String,
    pub run: String,
    pub record: PathBuf,
    pub notes: Vec<String>,
}

/// Why the worker refused, whole: a stable code, what to do, and the names that it is about.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerRefusal {
    pub code: String,
    pub advice: String,
    pub worker: String,
    pub names: Vec<String>,
    /// For a worker that is in use: since when (seconds since the epoch), else `0`; and where its program runs, else empty.
    pub since: i64,
    pub place: String,
    /// What a refused start is about, as the judge said it (its code, then its fields): the person's command tells it as every refused start
    /// is told.
    pub detail: String,
}

/// Why nothing was done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorkerFailure {
    Refused(WorkerRefusal),
    /// The daemon cannot answer now: the client repeats the call under the same id.
    Unavailable {
        why: String,
    },
}

/// The daemon's side of the workers' door. A call repeated under the same id changes nothing twice, and gets the same answer.
pub trait WorkerKeeper: Send + Sync {
    fn call(
        &self,
        call: CallId,
        what: WorkerCall,
    ) -> BoxFuture<'_, Result<WorkerDone, WorkerFailure>>;
}
