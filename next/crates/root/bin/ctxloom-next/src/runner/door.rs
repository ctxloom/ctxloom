//! The agent's door, as the runner serves it: hooks and permissions are the runner's own; the tools are the daemon's, asked
//! with `runner-wire` under the call's id, so that a call repeated by the agent changes nothing twice.
//!
//! The runner reads no role and no setting, and writes no login or key: the daemon puts what it knows into the command.

use std::sync::{Arc, OnceLock};

use futures::future::BoxFuture;
use run::domain::AskEnd;
use runner_wire::wire::{
    ChildCleared, ChildClosed, ChildOpened, ChildStopped, ClearChild, CloseChild, OpenChild,
    SendMessage, Sent, StopChild, Workers,
};
use runner_wire::{AskError, RunnerAsks};
use worker_ports::{
    AskAnswer, CallId, DoorError, DoorKeeper, MessageId, Tool, ToolAnswer, Way, WorkerInfo,
    WorkerName,
};

use runner_app::{Desk, Settled, Unasked};

use super::say::say;

/// Where the runner takes what a hook reports. The program's adapter reads the report; what it says of the agent is the body's.
pub trait HookSink: Send + Sync {
    /// The hook `event` was called with `payload`. Done when the run has the news, so that hooks are told in the order they came.
    /// The answer is what the hook prints: empty, or a text that the program takes into its conversation.
    fn heard(&self, event: String, payload: Vec<u8>) -> BoxFuture<'static, Vec<u8>>;
}

/// The sink of a door, filled once the agent's body is there: the door is served before the agent starts (the agent is told where
/// it is), and the body is made with the door's address.
pub type HookCell = Arc<OnceLock<Arc<dyn HookSink>>>;

pub struct RunnerDoor {
    asks: Arc<dyn RunnerAsks>,
    hooks: HookCell,
    desk: Option<Arc<Desk>>,
}

/// What the agent is told when nobody answered its ask in time: the words of the design, which say what to do next.
pub const NOBODY_ANSWERED: &str = "nobody has answered this ask in time: go on with something else";
/// What the agent is told when the person said no.
pub const SAID_NO: &str = "the person said no to this ask";
/// What the agent is told when its turn ended while it waited.
pub const TURN_ENDED: &str =
    "the turn that asked has ended, so this ask was closed: go on with something else";
/// What the agent is told when the run is over.
pub const RUN_IS_OVER: &str = "this run is over, so nobody can answer: go on with something else";

/// The one answer to an ask that the person denied: Claude's own word for it.
const DENY: &str = "deny";

impl RunnerDoor {
    /// A child's conversation is cleared, if the daemon says it is the caller's own.
    async fn cleared(&self, call: String, worker: WorkerName) -> Result<ToolAnswer, DoorError> {
        Ok(
            match refused(
                self.asks
                    .clear_child(
                        call,
                        ClearChild {
                            worker: worker.to_string(),
                        },
                    )
                    .await,
            )? {
                Ok(ChildCleared { worker, waits }) => ToolAnswer::Cleared {
                    worker: WorkerName::from(worker),
                    waits,
                },
                Err(refusal) => refusal,
            },
        )
    }

    pub fn new(asks: Arc<dyn RunnerAsks>) -> RunnerDoor {
        RunnerDoor {
            asks,
            hooks: HookCell::default(),
            desk: None,
        }
    }

    /// A door whose asks are put to the run through `desk`: without one nobody can be asked, and every ask is denied.
    pub fn asking(mut self, desk: Arc<Desk>) -> RunnerDoor {
        self.desk = Some(desk);
        self
    }

    /// Where the reports of the agent's hooks go once there is a sink; until then they are heard by nobody.
    pub fn hooks(&self) -> HookCell {
        Arc::clone(&self.hooks)
    }
}

fn way(way: Way) -> i32 {
    match way {
        Way::Wake => words::wire::Way::Wake,
        Way::Steer => words::wire::Way::Steer,
        Way::Urgent => words::wire::Way::Urgent,
        Way::Interrupt => words::wire::Way::Interrupt,
    }
    .into()
}

/// A refusal is the agent's answer; an ask that did not come to an answer is the door's, which the agent repeats.
fn refused<T>(done: Result<T, AskError>) -> Result<Result<T, ToolAnswer>, DoorError> {
    match done {
        Ok(answer) => Ok(Ok(answer)),
        Err(AskError::Refused(refusal)) => Ok(Err(ToolAnswer::Refused {
            why: say(&refusal),
            what_to_do: say(&refusal.advice()),
        })),
        Err(other) => Err(DoorError::new(say(&other))),
    }
}

impl DoorKeeper for RunnerDoor {
    /// A hook's report goes to the sink, if there is one, and the sink's answer is the hook's: empty when it has nothing to add.
    fn report(
        &self,
        _: CallId,
        event: String,
        payload: Vec<u8>,
    ) -> BoxFuture<'_, Result<Vec<u8>, DoorError>> {
        Box::pin(async move {
            match self.hooks.get() {
                Some(sink) => Ok(sink.heard(event, payload).await),
                None => Ok(Vec::new()),
            }
        })
    }

    /// A permission is put to the run, which holds the ask; this call waits until the run records how it ended. What the program
    /// asked to do goes to the run as it was sent and to nothing else: no log, no error, not this door's answer.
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
            let Some(desk) = &self.desk else {
                return denied("no one can be asked for a permission here");
            };
            match desk.ask(call.as_str(), &tool, input, options).await {
                Ok(Settled {
                    how: AskEnd::Answered,
                    option,
                }) if option == DENY => denied(SAID_NO),
                Ok(Settled {
                    how: AskEnd::Answered,
                    option,
                }) => Ok(AskAnswer::Allowed {
                    // What may run is what the program asked: nothing is changed on the way.
                    input: Vec::new(),
                    option,
                }),
                Ok(Settled {
                    how: AskEnd::Declined,
                    ..
                }) => denied(NOBODY_ANSWERED),
                Ok(Settled { .. }) => denied(TURN_ENDED),
                Err(Unasked::RunOver) => denied(RUN_IS_OVER),
                Err(Unasked::NotRecorded(_)) => Err(DoorError::new(
                    "the ask could not be recorded now".to_owned(),
                )),
            }
        })
    }

    fn tool(&self, call: CallId, tool: Tool) -> BoxFuture<'_, Result<ToolAnswer, DoorError>> {
        Box::pin(async move {
            let call = call.to_string();
            Ok(match tool {
                Tool::LaunchChild {
                    role,
                    task,
                    directory,
                } => match refused(
                    self.asks
                        .open_child(
                            call,
                            OpenChild {
                                role,
                                task,
                                directory,
                            },
                        )
                        .await,
                )? {
                    Ok(ChildOpened { worker, notes }) => ToolAnswer::Launched {
                        worker: WorkerName::from(worker),
                        notes,
                    },
                    Err(refusal) => refusal,
                },
                Tool::SendMessage { to, text, way: how } => match refused(
                    self.asks
                        .send_message(
                            call,
                            SendMessage {
                                to: to.to_string(),
                                text,
                                way: way(how),
                            },
                        )
                        .await,
                )? {
                    Ok(Sent { message }) => ToolAnswer::Sent {
                        message: MessageId::from(message.as_str()),
                    },
                    Err(refusal) => refusal,
                },
                Tool::ListWorkers => match refused(self.asks.list_workers().await)? {
                    Ok(Workers { workers }) => ToolAnswer::Workers(
                        workers
                            .into_iter()
                            .map(|s| WorkerInfo {
                                name: WorkerName::from(s.name),
                                role: s.role,
                                orchestrator: s.orchestrator,
                                state: s.state,
                            })
                            .collect(),
                    ),
                    Err(refusal) => refusal,
                },
                Tool::StopChild { worker } => match refused(
                    self.asks
                        .stop_child(
                            call,
                            StopChild {
                                worker: worker.to_string(),
                            },
                        )
                        .await,
                )? {
                    Ok(ChildStopped { worker }) => ToolAnswer::Stopped {
                        worker: WorkerName::from(worker),
                    },
                    Err(refusal) => refusal,
                },
                Tool::ClearChild { worker } => self.cleared(call, worker).await?,
                Tool::CloseChild {
                    worker,
                    with_children,
                } => match refused(
                    self.asks
                        .close_child(
                            call,
                            CloseChild {
                                worker: worker.to_string(),
                                with_children,
                            },
                        )
                        .await,
                )? {
                    Ok(closed) => closed_answer(closed),
                    Err(refusal) => refusal,
                },
            })
        })
    }
}

/// What the agent is told of a close: the worker, those closed before it, and the worktrees that were left where they are.
fn closed_answer(closed: ChildClosed) -> ToolAnswer {
    ToolAnswer::Closed {
        worker: WorkerName::from(closed.worker),
        children: closed.children.into_iter().map(WorkerName::from).collect(),
        kept: closed
            .kept
            .into_iter()
            .map(|k| worker_ports::KeptTree {
                worker: WorkerName::from(k.worker),
                folder: k.folder,
                ignored: k.ignored,
                not_removed_why: Some(k.not_removed_why).filter(|w| !w.is_empty()),
            })
            .collect(),
    }
}

#[cfg(test)]
#[path = "door.test.rs"]
mod tests;
