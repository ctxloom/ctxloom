//! DefaultStarter: starts the agent when the run begins. It starts work and returns; that the agent is ready, or could not
//! be started, is the body's own report and comes back as a fact.

use std::path::PathBuf;
use std::sync::Arc;

use run::domain::RunBegun;
use words::domain::Loadout;
use worker_ports::{ConversationId, MessageId, Place, Role, StartOrder};

use crate::domain::*;
use crate::handling::Wiring;
use crate::Handling;

#[derive(Clone, Debug, Default)]
pub struct DefaultStarter {
    pub handling: Arc<Handling>,
}

type Said = Result<Outputs<StarterSends>, Bug>;

/// The role as the run was launched with it. The run holds the loadout, which holds the program's settings as text.
pub(crate) fn role_of(loadout: &Loadout) -> Role {
    Role {
        name: loadout.role.clone(),
        program: loadout.program.clone(),
        model: loadout.model.clone(),
        effort: loadout.effort.clone(),
        settings: Some(loadout.settings.clone()).filter(|s| !s.is_empty()),
        // The folder is decided by the daemon and is in the loadout; what the role said about it is not this run's business.
        same_folder: false,
        place: match loadout.place.as_str() {
            "container" => Place::Container,
            _ => Place::Host,
        },
    }
}

fn order(wiring: &Wiring, event: &RunBegun) -> StartOrder {
    StartOrder {
        run: wiring.run.clone(),
        worker: wiring.worker.clone(),
        role: role_of(&event.loadout),
        guidance: event.loadout.guidance.clone(),
        resume: Some(event.resume.clone())
            .filter(|c| !c.is_empty())
            .map(ConversationId::from),
        directory: PathBuf::from(&event.loadout.folder),
        at: wiring.at,
        door: wiring.door.clone(),
        // The agent goes on with the turn that took them by itself; for a turn that is over there is nothing to go on with.
        ask_wait: wiring.ask_wait,
        trusted: event.loadout.trusted,
        continues: event
            .taken
            .iter()
            .map(|m| MessageId::from(m.as_str()))
            .collect(),
    }
}

impl Starter for DefaultStarter {
    /// Asked before every act: the agent is started once in a run, and by the process that began the run.
    async fn run_begun_verdict(
        &self,
        event: &RunBegun,
        _ctx: &ReactorContext,
    ) -> Result<Verdict<Outputs<StarterSends>>, Bug> {
        // A stop that was recorded before the begin starts no agent: the run is over as stopped.
        Ok(match self.handling.active() {
            Some(_) if !self.handling.started() && !event.stopped => Verdict::Deliver,
            _ => Verdict::Skip(Outputs::new()),
        })
    }

    async fn run_begun(&self, event: &RunBegun, _ctx: &ReactorContext) -> Said {
        let Some(wiring) = self.handling.active() else {
            return Ok(Outputs::new());
        };
        if !self.handling.first_start() {
            return Ok(Outputs::new());
        }
        let (body, order) = (Arc::clone(&wiring.body), order(wiring, event));
        // The body tells what came of it (`CouldNotStart` included) to its record; the answer here is of no use.
        drop(wiring.runtime.spawn_blocking(move || body.start(order)));
        Ok(Outputs::new())
    }

    async fn stream_deleted_verdict(
        &self,
        _ctx: &ReactorContext,
    ) -> Result<Verdict<Outputs<StarterSends>>, Bug> {
        Ok(Verdict::Skip(Outputs::new()))
    }

    async fn stream_deleted(&self, _ctx: &ReactorContext) -> Said {
        Ok(Outputs::new())
    }

    async fn stream_ended_verdict(
        &self,
        _ctx: &ReactorContext,
    ) -> Result<Verdict<Outputs<StarterSends>>, Bug> {
        Ok(Verdict::Skip(Outputs::new()))
    }

    async fn stream_ended(&self, _ctx: &ReactorContext) -> Said {
        Ok(Outputs::new())
    }
}
