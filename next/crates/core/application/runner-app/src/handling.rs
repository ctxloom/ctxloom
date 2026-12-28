//! What the reactors of one run share.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use tokio::runtime::Handle;
use words::domain::Text;
use worker_ports::{AgentBody, DoorAddress, RunId, WorkerAt, WorkerName};

use crate::{Desk, RunFacts};

/// What this process has for the run it began: the body, the facts, who it is.
#[derive(Clone)]
pub struct Wiring {
    pub body: Arc<dyn AgentBody>,
    pub facts: Arc<RunFacts>,
    /// The permission asks that the agent's calls wait on.
    pub desk: Arc<Desk>,
    pub worker: WorkerName,
    pub run: RunId,
    pub at: WorkerAt,
    pub door: DoorAddress,
    /// What a stop gives the agent to go before it is ended by force.
    pub grace: Duration,
    /// How long an ask may wait for the person.
    pub ask_wait: Duration,
    /// Runs what the reactors start: the body's calls wait on I/O and are not made on the reactor's own task.
    pub runtime: Handle,
}

/// The state that the reactors of a run share. Everything in it is this process's: nothing is read back from the record at a
/// start, since a run whose runner died is over and is never fed again.
#[derive(Default)]
pub struct Handling {
    wired: OnceLock<Wiring>,
    /// This process began the run (its own `BeginRun` was accepted): only then does a reactor act.
    begun: AtomicBool,
    started: AtomicBool,
    stopped: AtomicBool,
    /// The texts that were posted and not yet given, by message id.
    texts: Mutex<BTreeMap<String, Text>>,
    /// The ids that this process tried: a second try of the same id gives nothing.
    tried: Mutex<BTreeSet<String>>,
}

impl fmt::Debug for Handling {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Handling")
            .field("wired", &self.wired.get().is_some())
            .field("begun", &self.begun.load(Ordering::SeqCst))
            .finish_non_exhaustive()
    }
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Handling {
    /// Says what the process has. Once; the later calls are ignored.
    pub fn wire(&self, wiring: Wiring) {
        let _ = self.wired.set(wiring);
    }

    /// The process's own `BeginRun` was accepted.
    pub fn began(&self) {
        self.begun.store(true, Ordering::SeqCst);
    }

    /// What there is to act with, when this process began the run.
    pub(crate) fn active(&self) -> Option<&Wiring> {
        self.begun
            .load(Ordering::SeqCst)
            .then(|| self.wired.get())
            .flatten()
    }

    /// A stop has come, and the agent is ended, once, with everything it started: at once, without waiting for the stop to be recorded.
    /// A disk with no room cannot record it, and never keeps an agent running for that; the exit that follows is a stop's all the same.
    /// Nothing is done by a process that did not begin the run, or before it has what to act with.
    pub fn act_on_stop(&self) {
        let Some(wiring) = self.active() else { return };
        if !self.first_stop() {
            return;
        }
        wiring.facts.stop_asked();
        let (body, grace) = (Arc::clone(&wiring.body), wiring.grace);
        drop(wiring.runtime.spawn_blocking(move || body.stop(grace)));
    }

    /// The start is the first try's. True for the first call only.
    pub(crate) fn first_start(&self) -> bool {
        !self.started.swap(true, Ordering::SeqCst)
    }

    pub(crate) fn started(&self) -> bool {
        self.started.load(Ordering::SeqCst)
    }

    pub(crate) fn first_stop(&self) -> bool {
        !self.stopped.swap(true, Ordering::SeqCst)
    }

    pub(crate) fn stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    pub(crate) fn keep(&self, text: &Text) {
        locked(&self.texts).insert(text.id.clone(), text.clone());
    }

    pub(crate) fn text(&self, id: &str) -> Option<Text> {
        locked(&self.texts).get(id).cloned()
    }

    /// This process tried the id already.
    pub(crate) fn was_tried(&self, id: &str) -> bool {
        locked(&self.tried).contains(id)
    }

    /// The id was certainly not given: it is not tried, so that the run's next hand-over of it (it offers a refused message again)
    /// is acted on.
    pub(crate) fn untry(&self, id: &str) {
        locked(&self.tried).remove(id);
    }

    /// Notes the id as tried; true when it was not.
    pub(crate) fn first_try(&self, id: &str) -> bool {
        locked(&self.tried).insert(id.to_owned())
    }
}
