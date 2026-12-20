//! The runner's engine (runner-core's [`Engine`] port) over the engine's
//! child half ([`ChildEngine`]), started through the host's launcher. What
//! the engine says goes back to the machine as an [`Input::Observed`], on a
//! thread of its own that reads the child's observations until it exits.
//!
//! This is the one place a runner mints the right to feed its engine
//! (rule 6, design D12 (i)): from the recorded page the daemon cited when it
//! told the runner to act, which runner-core acts on once
//! (`just lint-feed-cited`).

use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;

use agent_feed_port::{ChildMessage, Clearing, Gate, MessageDelivery, Queueing, Recorded};
use coded_diagnostic::Diagnostic;
use run_ports::{ChildControl, ChildEngine, ChildError, ChildSpec, Launch, RunnerLauncher};
use runner_core::{Cause, Delivery, Engine, Message, Queued, RunnerError};

use super::machine::Input;

/// How long the engine is given to exit when it is ended.
const END_GRACE: Duration = Duration::from_secs(10);

/// One engine of a runner.
pub(crate) struct ChildHalf {
    pub child: Arc<dyn ChildEngine>,
    pub spec: ChildSpec,
    pub launcher: Arc<dyn RunnerLauncher>,
    /// Where the engine's observations go.
    pub inputs: Sender<Input>,
    pub control: Option<Box<dyn ChildControl>>,
}

/// The feed port's cause for runner-core's.
fn page(cause: &Cause) -> agent_feed_port::Cause {
    agent_feed_port::Cause {
        stream: cause.stream.clone(),
        sequence: cause.sequence,
    }
}

fn delivery(delivery: Delivery) -> MessageDelivery {
    match delivery {
        Delivery::Wake => MessageDelivery::Wake,
        Delivery::Steer => MessageDelivery::Steer,
        Delivery::Urgent => MessageDelivery::Urgent,
        Delivery::Interrupt => MessageDelivery::Interrupt,
    }
}

fn queued(queued: agent_feed_port::Queued) -> Queued {
    match queued {
        agent_feed_port::Queued::Written => Queued::Written,
        agent_feed_port::Queued::Held => Queued::Held,
        agent_feed_port::Queued::Interrupting => Queued::Interrupting,
        agent_feed_port::Queued::Already => Queued::Already,
    }
}

/// Post `line` to the engine's `feed` as the turn the recorded page `cause`
/// queued: the right to feed is minted here from that cited page, as
/// [`ChildHalf::tell`] mints it (`just lint-feed-cited` allows this file
/// alone). What the terminal run client posts to its TUI.
pub(crate) fn post_cited(
    feed: &dyn agent_feed_port::AgentFeed,
    cause: &agent_feed_port::Cause,
    delivery: MessageDelivery,
    line: &str,
) -> Result<(), String> {
    let recorded = Recorded::cited(Gate::TurnQueued, cause)
        .ok_or_else(|| "the feed cites no recorded page".to_string())?;
    feed.post_wake(recorded, delivery, line)
}

impl ChildHalf {
    fn steer_under(&self, gate: Gate, grant: &Cause, message: &Message) -> Result<Queued, String> {
        match &self.control {
            Some(control) => steer_under_grant(control.as_ref(), gate, grant, message),
            None => Err(RunnerError::WarningUntokened.code().to_string()),
        }
    }
}

/// Give `feed` the outage warning, or its withdrawal, `message` as a steer,
/// with the right to feed minted from `grant`, the page the daemon recorded
/// (`OutageWarnGated` of kind `Granted` at the attach for the warning, of kind `Withdrawn`
/// at the re-attach for the withdrawal; `just lint-feed-cited` allows this
/// file alone). A page that names no stream proves nothing recorded.
fn steer_under_grant(
    feed: &dyn agent_feed_port::AgentFeed,
    gate: Gate,
    grant: &Cause,
    message: &Message,
) -> Result<Queued, String> {
    let untokened = || RunnerError::WarningUntokened.code().to_string();
    let page = page(grant);
    let recorded = Recorded::cited(gate, &page).ok_or_else(untokened)?;
    let queueing = Queueing {
        turn: page.sequence,
        cause: page,
    };
    let fed = ChildMessage::new(message.id.clone(), message.text.clone());
    feed.send(recorded, &queueing, fed, delivery(message.delivery))
        .map(queued)
        .map_err(|unsent| unsent.error.code().to_string())
}

impl Engine for ChildHalf {
    fn start(&mut self, launch: &Launch, _resume: Option<&str>) -> Result<u32, ChildError> {
        let started = self
            .child
            .start(&self.spec, launch, self.launcher.as_ref())?;
        let pid = started.control.pid();
        let inputs = self.inputs.clone();
        let observations = started.observations;
        std::thread::spawn(move || {
            for observation in observations {
                if inputs.send(Input::Observed(observation)).is_err() {
                    break;
                }
            }
        });
        self.control = Some(started.control);
        Ok(pid)
    }

    fn tell(&mut self, cause: &Cause, message: &Message) -> Result<Queued, String> {
        let uncited = || {
            let error = RunnerError::FeedUncited {
                message: message.id.clone(),
            };
            error.code().to_string()
        };
        let page = page(cause);
        let (Some(control), Some(recorded)) =
            (&self.control, Recorded::cited(Gate::TurnQueued, &page))
        else {
            return Err(uncited());
        };
        // The page that queued the turn is the turn: no engine reads the
        // turn joined, and the wire's feed carries the page alone.
        let queueing = Queueing {
            turn: page.sequence,
            cause: page,
        };
        let fed = ChildMessage::new(message.id.clone(), message.text.clone());
        control
            .send(recorded, &queueing, fed, delivery(message.delivery))
            .map(queued)
            .map_err(|unsent| unsent.error.code().to_string())
    }

    fn warn(&mut self, grant: &Cause, message: &Message) -> Result<Queued, String> {
        self.steer_under(Gate::OutageWarned, grant, message)
    }

    fn withdraw(&mut self, grant: &Cause, message: &Message) -> Result<Queued, String> {
        self.steer_under(Gate::OutageWithdrawn, grant, message)
    }

    fn close_input(&mut self) {
        self.end();
    }

    fn interrupt(&mut self, cause: &Cause) {
        if let Some(control) = &self.control {
            let _ = control.interrupt(&page(cause));
        }
    }

    fn clear(&mut self, clear_id: &str, cause: &Cause) {
        let (Some(control), Some(recorded)) = (
            &self.control,
            Recorded::cited(Gate::ClearHanded, &page(cause)),
        ) else {
            return;
        };
        let clearing = Clearing {
            clear_id: clear_id.to_string(),
            cause: page(cause),
        };
        let _ = control.clear(recorded, &clearing);
    }

    fn end(&mut self) {
        if let Some(control) = &self.control {
            let _ = control.end(END_GRACE, None);
        }
    }

    fn kill(&mut self) {
        if let Some(control) = &self.control {
            let _ = control.end(Duration::ZERO, None);
        }
    }
}

#[cfg(test)]
#[path = "engine.test.rs"]
mod tests;
