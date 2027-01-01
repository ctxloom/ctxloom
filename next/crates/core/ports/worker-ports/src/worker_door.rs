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
    /// The workers of the new core, as the list shows them.
    List,
    /// One worker with its runs.
    Show {
        worker: String,
    },
}

/// What came of it: the worker, and the names of what it recorded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkerDone {
    pub worker: String,
    pub recorded: Vec<String>,
    /// For a start whose runner is the person's own command: the run that she is to serve.
    pub run: Option<RunPlace>,
    /// For a stop or a clear: whether the worker had a run, and for a stop whether that run is over when the answer comes.
    pub had_run: bool,
    pub over: bool,
    /// For a list: the workers.
    pub lines: Vec<WorkerLine>,
    /// For a show: the worker with its runs.
    pub shown: Option<WorkerShown>,
}

/// One worker in the list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkerLine {
    pub name: String,
    pub role: String,
    /// `starting`, `working`, `idle`, `stopped`, `given-up`, `damaged` (its run record cannot be opened), `unreadable` (a page of the daemon's own record of it cannot be read) or `closing`.
    pub state: String,
    /// Since when it is so (seconds since the epoch), or `0` when that is not known.
    pub since: i64,
    /// The worker that spawned it, or empty.
    pub spawner: String,
    pub title: String,
}

/// One run of a worker.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunSummary {
    pub number: u32,
    pub since: i64,
    /// `0` while it runs.
    pub until: i64,
    /// `working` while it runs, else how it ended: `exited`, `killed`, `stopped`, `could-not-start`, `limit`, `cleared`, `upgrade`,
    /// `runner-lost` or `ended`.
    pub how: String,
    pub code: i32,
    pub signal: i32,
}

/// One worker with its runs and where it works.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkerShown {
    pub line: WorkerLine,
    pub runs: Vec<RunSummary>,
    pub folder: String,
    pub children: Vec<String>,
    /// What is owed to the worker and not done with: accepted, and neither answered nor taken off.
    pub waiting: Vec<WaitingMessage>,
}

/// A message that waits for a worker.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WaitingMessage {
    pub from: String,
    /// When it was accepted (seconds since the epoch).
    pub at: i64,
    /// The first line of its text.
    pub line: String,
    /// `wake`, `steer`, `urgent` or `interrupt`.
    pub way: String,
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
    Refused(Box<WorkerRefusal>),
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

    /// As [`WorkerKeeper::call`], for a call that may speak before it answers: a note for the person that is true while the call waits (the
    /// run before is being cleaned up) is sent on `say` at once, and is then not among the answer's notes. A keeper that has nothing to say
    /// early leaves `say` unused.
    fn call_saying(
        &self,
        call: CallId,
        what: WorkerCall,
        _say: futures::channel::mpsc::UnboundedSender<String>,
    ) -> BoxFuture<'_, Result<WorkerDone, WorkerFailure>> {
        self.call(call, what)
    }

    /// Keeps a start whose runner is her own command: returns when the run's lock is taken (the call that asked is then over), or when
    /// `hung_up` is ready first, which is that command gone before it took the lock: the start is then over, and the keeper records it
    /// as it records a runner that never came. A keeper that has nothing to keep returns at once.
    fn keep_start(
        &self,
        _place: RunPlace,
        _hung_up: BoxFuture<'static, ()>,
    ) -> BoxFuture<'static, ()> {
        Box::pin(async {})
    }
}
