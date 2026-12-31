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
}

/// One message to give the agent. The caller has recorded it already.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandOver {
    pub message: MessageId,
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

/// One agent, driven by the runner. Each call may run beside the others: a stop never waits for a start or a hand-over.
pub trait AgentBody: Send + Sync {
    /// The ways this program can take a message; a way it lacks is lowered by `worker_rules::lowered`.
    fn ways(&self) -> &'static [Way];
    /// Whether the settings of `role` leave the program's own prompts off, as the program's adapter reads them.
    fn prompts_off(&self, role: &Role) -> bool;
    /// Launched; that it is ready comes as a [`Seen`](crate::Seen).
    fn start(&self, order: StartOrder) -> Result<(), StartError>;
    /// Returns when the body can take a hand-over; the runner asks the run for the next one only then, so that what is posted
    /// while the body cannot take one is decided on together, by urgency, when it can. The default can always.
    fn ready_for_hand_over(&self) {}
    /// The run decided to hand these over (the one that is about to be, and those that its decision hands over after it): called
    /// before the first of them, so that a turn of the agent that ends before the others are looked at is known to go on for them.
    /// Each is then handed over by `hand_over`, which may refuse it. The default knows nothing of it.
    fn will_hand_over(&self, _messages: &[MessageId]) {}
    /// The conversation holds this message already and has not answered it: the agent has it, and the end of its turn answers it. It is
    /// not given again. Called when the run hands it over and its program's record has been looked at. The default knows nothing of it.
    fn holds_already(&self, _message: &MessageId) {}
    /// The run decided to hand this message over and will not: the conversation holds it already, and either a turn answered it, or no
    /// turn goes on with it (the agent was not told to go on by itself). It was named by `will_hand_over`; whatever the body noted of it
    /// is forgotten, so that no turn goes on for it for ever. The default knows nothing of it.
    fn not_handed(&self, _message: &MessageId) {}
    /// `Ok`: the agent has the message, once (the same message handed over again is `Ok` too and is not given again).
    /// `Err(NotGiven::NotTaken)`: certainly not given. `Err(NotGiven::MaybeGiven)`: perhaps given, never offered as new.
    fn hand_over(&self, given: HandOver) -> Result<(), NotGiven>;
    /// Returns when the agent has exited, everything it started has been killed (the system may take a moment more to finish
    /// the dying of one that is not the agent's own) and the record has answered that it is over, so that the caller may end
    /// its program next. A record that hangs is not waited for without end.
    fn stop(&self, grace: Duration);
}
