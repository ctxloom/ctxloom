//! What the reactor `agent-driver` holds: the means to act on the agent (its body, the facts it tells the run, the desk of its asks) and where
//! it runs. It remembers nothing of what happened: the run decides, and every event that the reactor acts on carries what the act needs. It
//! exists only in the process that began the run: a process that did not begin it has none, and acts in nothing.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::runtime::Handle;
use words_v2::domain::{Ending, Launch, Urgency};
use worker_ports::{
    AgentBody, ConversationId, DoorAddress, Place, Role, RunId, StartOrder, WorkerAt, WorkerName,
};
use worker_rules::Way;

use crate::{Desk, Facts};

/// What the runner reads of the launch before the program is started: the entries of servers, which are not in the event since one can hold
/// a secret, compared with those that were judged by the content id. What is read is read again by the start: nothing of it is kept.
pub trait Reading: Send + Sync {
    /// What the run began with is noted where the person is told (what the start says is missing).
    fn begun(&self, _launch: &Launch) {}
    /// What the launch's conversation holds of the guidance, read from the program's own file before the start, and the servers that its
    /// earlier start had and this has not. Nothing of the conversation (none, or it cannot be read): the launch's guidance is what the agent
    /// has.
    fn holds_of(&self, _launch: &Launch) -> Holds {
        Holds::default()
    }
    /// Reads the library once for the start and compares it with what was judged, in the same step: the names of the servers whose entry
    /// is not the one that was judged (none if all are, and also where there is no server), and what was read, which the start uses.
    fn read(&self, launch: &Launch) -> Readout;
    /// Whether the conversation `conversation`, which the run looks in, holds the message `id` (in `directory`, where the agent works),
    /// and has answered it. The agent that is resumed knows what its conversation holds: it is not given it again. Nothing held where
    /// nothing can be said: then it is given again, under the same id.
    fn holds(&self, _directory: &str, _conversation: &str, _id: &str) -> Held {
        Held::default()
    }
    /// Whether the conversation of the launch can be resumed: its file is there. Nothing was ever written to one whose file is not, and
    /// the program that is told to resume it fails.
    fn resumable(&self, _launch: &Launch) -> bool {
        true
    }
    /// Whether the last turn of the launch's conversation is open: the program was cut in it, and is told to go on with it only then.
    fn last_turn_open(&self, _launch: &Launch) -> bool {
        false
    }
}

/// What the conversation that a run goes on with holds of the guidance, by name and content id, and what it has lost since its start.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Holds {
    /// The conversation's file could be read: the two lists are its own, and not the launch's.
    pub from_conversation: bool,
    /// What its system prompt says, and what hooks gave it since its last compaction; an empty id: told that it no longer holds.
    pub from_start: Vec<(String, String)>,
    pub by_hooks: Vec<(String, String)>,
    /// Servers that the earlier start had and this has not.
    pub gone: Vec<String>,
}

/// What a reading of the library for a start came to.
#[derive(Clone, Debug, Default)]
pub struct Readout {
    pub differs: Vec<String>,
    pub read: Option<worker_ports::Read>,
}

/// What the conversation holds of one message that an earlier run was passed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub held: bool,
    pub answered: bool,
}

/// Reads nothing: what was judged is taken to be what is there. For a run that has no server in its launch.
pub struct Judged;

impl Reading for Judged {
    fn read(&self, _: &Launch) -> Readout {
        Readout::default()
    }
}

/// What this process has for the run it began: the means to act on the agent, and where it is. Nothing that happened is kept.
pub struct Driving {
    /// The agent, which only this holds.
    pub body: Arc<dyn AgentBody>,
    /// What the body saw, told to the run.
    pub facts: Arc<Facts>,
    /// The permission asks that the agent's calls wait on.
    pub desk: Arc<Desk>,
    /// Where the agent runs and what it is told of the door.
    pub setting: DrivingSetting,
    /// What reads the servers of the launch and compares them with those that were judged.
    pub reading: Arc<dyn Reading>,
    /// Runs what the reactor starts: the body's calls wait on I/O and are not made on the reactor's own task.
    pub runtime: Handle,
}

/// What the program that makes the process says, and the run does not.
#[derive(Clone, Debug)]
pub struct DrivingSetting {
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
        setting: DrivingSetting,
        runtime: Handle,
    ) -> Driving {
        Driving {
            body,
            facts,
            desk,
            setting,
            reading: Arc::new(Judged),
            runtime,
        }
    }

    /// The way the servers of the launch are read.
    #[must_use]
    pub fn reading(mut self, reading: Arc<dyn Reading>) -> Driving {
        self.reading = reading;
        self
    }

    /// The agent is ended, and the run's end is told when the program has gone. An end that is asked again is taken again by the body and
    /// by the run, so nothing is remembered of it. It does not wait: the program's exit is told as a fact.
    pub fn end(&self, _how: Ending) {
        let (body, grace) = (Arc::clone(&self.body), self.setting.grace);
        drop(self.runtime.spawn_blocking(move || body.stop(grace)));
    }

    /// As [`Driving::end`], and waits until the program has gone: for a way out of the process that must leave nothing of the agent behind.
    pub async fn end_and_wait(&self, _how: Ending) {
        let (body, grace) = (Arc::clone(&self.body), self.setting.grace);
        let _ = self.runtime.spawn_blocking(move || body.stop(grace)).await;
    }

    /// Whether the agent of this launch goes on by itself with the turn that was cut: the launch says the cut was not on purpose, its
    /// conversation can be resumed and its last turn is open, and the program takes it in pipes.
    pub(crate) fn goes_on(&self, launch: &Launch) -> bool {
        self.setting.at == WorkerAt::Pipes
            && launch.resumes_cut_turn
            && !launch.conversation.is_empty()
            && self.reading.resumable(launch)
            && self.reading.last_turn_open(launch)
    }

    /// The order for the body, from what the run was launched with (which RunPrepared carries).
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
            // The turn that was cut goes on by the program's own way, only if it is open, and never after a cut on purpose.
            goes_on: self.goes_on(launch),
            ask_wait: Some(launch.waits.ask)
                .filter(|ask| *ask > 0)
                .map_or(self.setting.ask_wait, |ask| {
                    Duration::from_secs(u64::from(ask))
                }),
            trusted: launch.trusted,
            read: None,
            started_empty: !launch.conversation.is_empty() && !resumable,
            waits_out_limit: !self.facts.one_off(),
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
