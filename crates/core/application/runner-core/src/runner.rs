//! The runner's machine.

use run_ports::ChildObservation;

use crate::context::LaunchContext;
use crate::fact::{Applied, Cause, Message, Took};
use crate::filter::Filter;
use crate::ports::{Clock, Engine, Link};

/// One session's runner.
pub struct Runner<E: Engine, L: Link, C: Clock> {
    context: LaunchContext,
    filter: Filter,
    engine: E,
    link: L,
    clock: C,
}

impl<E: Engine, L: Link, C: Clock> Runner<E, L, C> {
    /// A runner attached to its daemon, its engine not yet started.
    pub fn new(context: LaunchContext, engine: E, link: L, clock: C) -> Self {
        let filter = Filter::new(context.grant.clone());
        Runner {
            context,
            filter,
            engine,
            link,
            clock,
        }
    }

    /// Start the engine the context names.
    pub fn start(&mut self) {}

    /// Give the engine the messages of `cause`, once.
    pub fn feed(&mut self, cause: Cause, messages: Vec<Message>) -> Took {
        let _ = (cause, messages);
        Took::NoEngine
    }

    /// End the engine gracefully, for good.
    pub fn close(&mut self, cause: Cause) -> Applied {
        let _ = cause;
        Applied::NotApplicable
    }

    /// Kill the engine, for good.
    pub fn stop(&mut self, cause: Cause) -> Applied {
        let _ = cause;
        Applied::NotApplicable
    }

    /// The engine called `ready_to_die`.
    pub fn ready_to_die(&mut self) {}

    /// The engine said `observation`.
    pub fn observe(&mut self, observation: ChildObservation) {
        let _ = observation;
    }

    /// The link to the daemon broke.
    pub fn severed(&mut self) {}

    /// The link to the daemon is back.
    pub fn restored(&mut self) {}

    /// The clock moved: act on whatever is due.
    pub fn tick(&mut self) {
        let _ = (&self.context, &mut self.engine, &mut self.link, &self.clock);
    }

    /// The grant this runner applies to its agent's tools.
    pub fn filter(&self) -> &Filter {
        &self.filter
    }

    /// The engine has ended for good: the runner may exit.
    pub fn ended(&self) -> bool {
        false
    }
}

#[cfg(test)]
#[path = "runner.test.rs"]
mod tests;
