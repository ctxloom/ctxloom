use std::path::PathBuf;
use std::time::Duration;

use worker_rules::{MessageId, Way};

use crate::ids::{failure, ConversationId, DoorAddress, RunId, WorkerName};
use coded_diagnostic::{Arg, Diagnostic};
use std::fmt;

/// The version of what the runner says when it connects and the daemon answers: the one of `runner-wire`, kept in one place.
pub use runner_wire::PROTOCOL;

/// Where the person sits: in the terminal, or at pipes (a child).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkerAt {
    Terminal,
    Pipes,
}

/// Where a role's program runs. `Container` is refused in this slice, so a role says it and the refusal is the daemon's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Host,
    Container,
}

/// A role as the order carries it. ctxloom reads none of `settings`: they are the program's own words, handed to its adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Role {
    pub name: String,
    pub program: String,
    pub model: String,
    pub effort: String,
    /// The program's own permission settings, text the adapter reads; `None` leaves the program's defaults.
    pub settings: Option<String>,
    /// A child of this role works in its starter's folder and not in a worktree of its own.
    pub same_folder: bool,
    pub place: Place,
}

/// What the reactor read for the start, handed to the body in the order and used in that one step: the host's surroundings know its type, and
/// nothing of it is kept between the events. Not a secret in a Debug.
#[derive(Clone)]
pub struct Read(pub std::sync::Arc<dyn std::any::Any + Send + Sync>);

impl fmt::Debug for Read {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Read(..)")
    }
}

impl PartialEq for Read {
    fn eq(&self, other: &Read) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Read {}

/// Everything the body needs to bring one agent up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartOrder {
    pub run: RunId,
    pub worker: WorkerName,
    pub role: Role,
    pub guidance: String,
    /// Resume this conversation; `None` starts a new one.
    pub resume: Option<ConversationId>,
    /// The folder the worker works in: its worktree, or the starter's own when the role says `same_folder`.
    pub directory: PathBuf,
    pub at: WorkerAt,
    pub door: DoorAddress,
    /// Whether its agent is told to go on by itself with the turn that was cut (the program's own way), unless the cut was on purpose.
    /// The messages of that turn that the conversation holds are found at the hand-over of each, when the run hands them over: not given
    /// to the agent again, and the end of that turn answers them.
    pub goes_on: bool,
    /// How long an ask of the agent may wait for the person (the setting `ask.wait`, as the order said): the agent's program is told to
    /// wait as long. Zero: not told, and the program's own limit stands.
    pub ask_wait: std::time::Duration,
    /// Whether the person has agreed to the project the agent works in, as the daemon decided it for this start. Not trusted (the
    /// default of a start that does not say): the program is started without the project's own settings, by its own switch.
    pub trusted: bool,
    /// The conversation that was to be resumed was gone or unreadable, so that the program starts with an empty one: told to the run.
    pub started_empty: bool,
    /// A child's program waits out a usage limit by itself: not a one-off request's, whose turn ends at the limit.
    pub waits_out_limit: bool,
    /// What the reactor read of the library for this start and compared with what was judged, for the surroundings to make the agent's home
    /// from exactly that; none where the order has no library.
    pub read: Option<Read>,
}

/// One message to write to the agent, in the given way. The run decided it and recorded it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandOver {
    pub message: MessageId,
    /// The worker whose agent it is: the program's id of the message is made from it.
    pub worker: WorkerName,
    pub text: String,
    pub way: Way,
}

failure!(
    /// The agent could not be started.
    StartError,
    "start-failed"
);
failure!(
    /// Certain that nothing of the message left us: the caller may offer it again.
    NotTaken,
    "not-taken"
);
failure!(
    /// Not certain that nothing of the message left us: the agent may have it, now or later. The caller must neither
    /// give it again as new (the agent might do it twice) nor take it for answered: it keeps the message recorded as
    /// given, and what it does about one that may be lost is the worker's (given again by the next run, or put
    /// in the person's inbox as perhaps lost).
    MaybeGiven,
    "maybe-given"
);

/// Why a message was not given, and what the caller learns from each answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotGiven {
    /// Certainly not given.
    NotTaken(NotTaken),
    /// Perhaps given.
    MaybeGiven(MaybeGiven),
}

impl Diagnostic for NotGiven {
    fn code(&self) -> &str {
        match self {
            NotGiven::NotTaken(e) => e.code(),
            NotGiven::MaybeGiven(e) => e.code(),
        }
    }
    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            NotGiven::NotTaken(e) => e.args(),
            NotGiven::MaybeGiven(e) => e.args(),
        }
    }
}
impl fmt::Display for NotGiven {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}
impl std::error::Error for NotGiven {}
impl From<NotTaken> for NotGiven {
    fn from(e: NotTaken) -> Self {
        NotGiven::NotTaken(e)
    }
}
impl From<MaybeGiven> for NotGiven {
    fn from(e: MaybeGiven) -> Self {
        NotGiven::MaybeGiven(e)
    }
}

/// What came of a write that was begun: waited for by whoever may wait, and never by the run's stream.
pub struct Written(std::sync::mpsc::Receiver<Result<(), NotGiven>>);

impl Written {
    /// A write whose answer is sent on the other end.
    pub fn pending() -> (std::sync::mpsc::Sender<Result<(), NotGiven>>, Written) {
        let (told, heard) = std::sync::mpsc::channel();
        (told, Written(heard))
    }

    /// A write that is over already.
    pub fn done(result: Result<(), NotGiven>) -> Written {
        let (told, written) = Written::pending();
        let _ = told.send(result);
        written
    }

    /// Waits for the answer. A writer that is gone without one wrote nothing.
    pub fn wait(self) -> Result<(), NotGiven> {
        self.0.recv().unwrap_or_else(|_| {
            Err(NotGiven::NotTaken(NotTaken::new(
                "the agent's writer is gone",
            )))
        })
    }
}

/// One agent, driven by the runner. Each call may run beside the others. It holds handles and nothing else: whether a turn runs, what
/// was given and what was taken are the run's, which decides by the program's words.
pub trait AgentBody: Send + Sync {
    /// The ways this program can take a message; a way it lacks is lowered by `worker_rules::lowered`.
    fn ways(&self) -> &'static [Way];
    /// Whether the settings of `role` leave the program's own prompts off, as the program's adapter reads them.
    fn prompts_off(&self, role: &Role) -> bool;
    /// Launched; that it is ready comes as a [`Seen`](crate::Seen). Returns when the process is born or the start failed.
    fn start(&self, order: StartOrder) -> Result<(), StartError>;
    /// Begins to write the text under the message's own id in the given way, and returns at once: the writes go in the order in which they
    /// were begun, whether a text or an interrupt, and what came of this one is [`Written::wait`]'s. `Ok`: the program has the text (the same
    /// id written again is no second turn of the program's). `Err(NotGiven::NotTaken)`: certainly not written. `Err(NotGiven::MaybeGiven)`:
    /// perhaps written.
    fn hand_over(&self, given: HandOver) -> Written;
    /// Asks the program to cut the turn that runs: one write, nothing waited for. What comes of it is the turn's end, as a word of the
    /// program's. A second one meets an idle program and does nothing.
    fn interrupt(&self) -> Written;
    /// Returns when the agent has exited, everything it started has been killed (the system may take a moment more to finish
    /// the dying of one that is not the agent's own) and the record has answered that it is over, so that the caller may end
    /// its program next. A record that hangs is not waited for without end.
    fn stop(&self, grace: Duration);
}
