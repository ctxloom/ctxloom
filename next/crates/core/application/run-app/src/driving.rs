//! What the reactor `agent-driver` holds: the agent, and what the agent was launched with. This is the one private state of the runner,
//! and it exists only in the process that began the run: a process that did not begin it has none, and acts in nothing.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use tokio::runtime::Handle;
use words_v2::domain::{Ending, Launch, Urgency};
use worker_ports::{
    AgentBody, ConversationId, DoorAddress, Place, Role, RunId, StartOrder, WorkerAt, WorkerName,
};
use worker_rules::Way;

use crate::{Desk, Facts};

/// What the runner reads of the launch before the program is started: the entries of servers, which are not in the event since one can hold
/// a secret, compared with those that were judged by the content id.
pub trait Reading: Send + Sync {
    /// The names of the servers whose entry is not the one that was judged; none if all are, and also where there is no server.
    fn differs(&self, launch: &Launch) -> Vec<String>;
    /// Whether the conversation of the launch holds the message `id`, which an earlier run was passed, and whether it has answered it.
    /// Asked when the message is handed over, and not before the launch. The agent that is resumed knows what its conversation holds: it
    /// is not given it again. Nothing held where nothing can be said: then it is given again, under the same id.
    fn holds(&self, _launch: &Launch, _id: &str) -> Held {
        Held::default()
    }
    /// Whether the conversation of the launch can be resumed: its file is there. Nothing was ever written to one whose file is not, and
    /// the program that is told to resume it fails.
    fn resumable(&self, _launch: &Launch) -> bool {
        true
    }
}

/// What the conversation of a launch holds of one message that an earlier run was passed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub held: bool,
    pub answered: bool,
}

/// Reads nothing: what was judged is taken to be what is there. For a run that has no server in its launch.
pub struct Judged;

impl Reading for Judged {
    fn differs(&self, _: &Launch) -> Vec<String> {
        Vec::new()
    }
}

/// What this process has for the run it began.
pub struct Driving {
    /// The agent, which only this holds.
    pub body: Arc<dyn AgentBody>,
    /// What the body saw, told to the run.
    pub facts: Arc<Facts>,
    /// The permission asks that the agent's calls wait on.
    pub desk: Arc<Desk>,
    /// Where the agent runs and what it is told of the door.
    pub setting: Setting,
    /// What reads the servers of the launch and compares them with those that were judged.
    pub reading: Arc<dyn Reading>,
    /// Runs what the reactor starts: the body's calls wait on I/O and are not made on the reactor's own task.
    pub runtime: Handle,
    begun: AtomicBool,
    started: AtomicBool,
    /// What the run was launched with, kept from the event of its start: the event that says the agent is to be started does not carry it.
    launch: OnceLock<Launch>,
}

/// What the program that makes the process says, and the run does not.
#[derive(Clone, Debug)]
pub struct Setting {
    /// The name the body knows the agent's worker by: for a one-off request, its session.
    pub worker: WorkerName,
    pub at: WorkerAt,
    pub door: DoorAddress,
    /// What a stop gives the agent to go before it is ended by force.
    pub grace: Duration,
    /// How long an ask of the agent may wait for the person.
    pub ask_wait: Duration,
}

impl Driving {
    pub fn new(
        body: Arc<dyn AgentBody>,
        facts: Arc<Facts>,
        desk: Arc<Desk>,
        setting: Setting,
        runtime: Handle,
    ) -> Driving {
        Driving {
            body,
            facts,
            desk,
            setting,
            reading: Arc::new(Judged),
            runtime,
            begun: AtomicBool::new(false),
            started: AtomicBool::new(false),
            launch: OnceLock::new(),
        }
    }

    /// The way the servers of the launch are read.
    #[must_use]
    pub fn reading(mut self, reading: Arc<dyn Reading>) -> Driving {
        self.reading = reading;
        self
    }

    /// This process began the run: set before the run is begun, since the reactor runs as soon as the event is recorded.
    pub fn began(&self) {
        self.begun.store(true, Ordering::SeqCst);
    }

    /// This process's agent is the one of the run before, and goes on in this run after a typed clear: nothing is started for it, and what
    /// ends the run ends it. What the run was launched with is kept as it was, for a stop and an end.
    pub fn took_over(&self, launch: &Launch) {
        self.began();
        self.started.store(true, Ordering::SeqCst);
        self.keep(launch);
    }

    pub(crate) fn active(&self) -> bool {
        self.begun.load(Ordering::SeqCst)
    }

    /// True for the first call only: the agent is started once.
    pub(crate) fn first_start(&self) -> bool {
        !self.started.swap(true, Ordering::SeqCst)
    }

    pub(crate) fn started(&self) -> bool {
        self.started.load(Ordering::SeqCst)
    }

    /// The agent is ended, and the run's end is told when the program has gone: `how` is what that end is. An end that is asked again is
    /// taken again by the body and by the run, so nothing is remembered of it. If nothing has been started there is no program to end,
    /// and the run ends at once (and none is started afterwards). It does not wait: the program's exit is told as a fact.
    pub fn end(&self, how: Ending) {
        self.facts.ending(how);
        // The start is claimed for good: a program that was not started is not started after this, whichever of the two comes first.
        if self.first_start() {
            let facts = Arc::clone(&self.facts);
            drop(self.runtime.spawn(async move { facts.end_now(how).await }));
            return;
        }
        let (body, grace) = (Arc::clone(&self.body), self.setting.grace);
        drop(self.runtime.spawn_blocking(move || body.stop(grace)));
    }

    /// As [`Driving::end`], and waits until the program has gone: for a way out of the process that must leave nothing of the agent behind.
    pub async fn end_and_wait(&self, how: Ending) {
        self.facts.ending(how);
        if self.first_start() {
            return;
        }
        let (body, grace) = (Arc::clone(&self.body), self.setting.grace);
        let _ = self.runtime.spawn_blocking(move || body.stop(grace)).await;
    }

    pub(crate) fn keep(&self, launch: &Launch) {
        if launch.waits.ask > 0 {
            self.desk
                .waits(Duration::from_secs(u64::from(launch.waits.ask)));
        }
        let _ = self.launch.set(launch.clone());
    }

    /// What the run was launched with, once it has begun here.
    pub fn launched(&self) -> Option<&Launch> {
        self.launch.get()
    }

    pub(crate) fn launch(&self) -> Option<&Launch> {
        self.launch.get()
    }

    /// Whether the agent of this launch goes on by itself with the turn that was cut: the launch says the cut was not on purpose, its
    /// conversation can be resumed, and the program takes it in pipes. Only then does a message that the conversation holds and no
    /// turn answered have a turn that answers it.
    pub(crate) fn goes_on(&self, launch: &Launch) -> bool {
        self.setting.at == WorkerAt::Pipes
            && launch.resumes_cut_turn
            && (launch.conversation.is_empty() || self.reading.resumable(launch))
    }

    /// The order for the body, from what the run was launched with.
    pub(crate) fn order(&self, launch: &Launch) -> StartOrder {
        let resumable = launch.conversation.is_empty() || self.reading.resumable(launch);
        if !resumable {
            eprintln!(
                "note: the conversation of {} cannot be resumed (it is gone or cannot be read): the program starts with an empty conversation",
                self.facts.run()
            );
        }
        let guidance: Vec<&str> = launch.guidance.iter().map(|g| g.text.as_str()).collect();
        StartOrder {
            run: RunId::from(self.facts.run()),
            worker: self.setting.worker.clone(),
            role: Role {
                name: launch.opening.role.clone(),
                program: launch.program.clone(),
                model: launch.model.clone(),
                effort: launch.effort.clone(),
                // [inferred] The program's own permission settings are the launch's `permissions`, as text.
                settings: Some(launch.permissions.clone()).filter(|p| !p.is_empty()),
                same_folder: false,
                place: if launch.place.image.is_empty() {
                    Place::Host
                } else {
                    Place::Container
                },
            },
            guidance: guidance.join("\n\n"),
            resume: Some(launch.conversation.clone())
                .filter(|c| !c.is_empty() && resumable)
                .map(ConversationId::from),
            directory: PathBuf::from(&launch.opening.directory),
            at: self.setting.at,
            door: self.setting.door.clone(),
            // The turn that was cut goes on by the program's own way, unless the cut was on purpose (the launch says so).
            goes_on: launch.resumes_cut_turn && resumable,
            ask_wait: Some(launch.waits.ask)
                .filter(|ask| *ask > 0)
                .map_or(self.setting.ask_wait, |ask| {
                    Duration::from_secs(u64::from(ask))
                }),
            trusted: launch.trusted,
        }
    }
}

/// The way of delivery as the body knows it.
pub fn way_of(urgency: Urgency) -> Way {
    match urgency {
        Urgency::Interrupt => Way::Interrupt,
        Urgency::Urgent => Way::Urgent,
        Urgency::Steer => Way::Steer,
        Urgency::Wake => Way::Wake,
    }
}
