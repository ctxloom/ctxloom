//! The agent's door as the runner of a run on `run-v2` serves it: its hooks and its tools are the door of today's runner, and the
//! agent's asks for a permission are put to the run's own desk (`run-app`), which keeps them and their time.

use std::sync::Arc;

use super::door::{HookCell, RunnerDoor, NOBODY_ANSWERED, RUN_IS_OVER, SAID_NO, TURN_ENDED};
use futures::future::BoxFuture;
use run_app::{Desk, Unasked};
use run_v2::domain::AskHow;
use runner_wire::RunnerAsks;
use worker_ports::{AskAnswer, CallId, DoorError, DoorKeeper, Tool, ToolAnswer};

/// The one answer to an ask that the person denied: Claude's own word for it.
const DENY: &str = "deny";

pub struct RunDoor {
    inner: RunnerDoor,
    /// The desk of the run that is the agent's now: a run that goes on after a typed clear puts another in its place.
    desk: std::sync::Mutex<Arc<Desk>>,
}

impl RunDoor {
    /// A door whose tools go to the daemon through `asks` and whose asks go to `desk`.
    pub fn new(asks: Arc<dyn RunnerAsks>, desk: Arc<Desk>) -> RunDoor {
        RunDoor {
            inner: RunnerDoor::new(asks),
            desk: std::sync::Mutex::new(desk),
        }
    }

    /// The agent's asks are put to `desk` from now on: the run that took over after a typed clear holds them.
    pub fn switch(&self, desk: Arc<Desk>) {
        *self
            .desk
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = desk;
    }

    fn desk(&self) -> Arc<Desk> {
        Arc::clone(
            &self
                .desk
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }
    /// Where the reports of the agent's hooks go once there is a sink.
    pub fn hooks(&self) -> HookCell {
        self.inner.hooks()
    }
}

impl DoorKeeper for RunDoor {
    fn report(
        &self,
        call: CallId,
        event: String,
        payload: Vec<u8>,
    ) -> BoxFuture<'_, Result<Vec<u8>, DoorError>> {
        self.inner.report(call, event, payload)
    }

    /// A permission is put to the run, which holds the ask; this call waits until the run records how it ended. What the program asked
    /// to do goes to the run as it was sent and to nothing else: no log, no error, not this door's answer.
    fn ask(
        &self,
        call: CallId,
        tool: String,
        input: Vec<u8>,
        options: Vec<String>,
    ) -> BoxFuture<'_, Result<AskAnswer, DoorError>> {
        Box::pin(async move {
            let denied = |why: &str| {
                Ok(AskAnswer::Denied {
                    why: why.to_owned(),
                })
            };
            let desk = self.desk();
            match desk.ask(call.as_str(), &tool, input, options).await {
                Ok(settled) => match (settled.how, settled.option.as_str()) {
                    (AskHow::Answered, DENY) => denied(SAID_NO),
                    (AskHow::Answered, _) => Ok(AskAnswer::Allowed {
                        // What may run is what the program asked: nothing is changed on the way.
                        input: Vec::new(),
                        option: settled.option,
                    }),
                    (AskHow::Declined, _) => denied(NOBODY_ANSWERED),
                    _ => denied(TURN_ENDED),
                },
                Err(Unasked::RunOver) => denied(RUN_IS_OVER),
                Err(Unasked::NotRecorded(_)) => Err(DoorError::new(
                    "the ask could not be recorded now".to_owned(),
                )),
            }
        })
    }

    fn tool(&self, call: CallId, tool: Tool) -> BoxFuture<'_, Result<ToolAnswer, DoorError>> {
        self.inner.tool(call, tool)
    }
}
