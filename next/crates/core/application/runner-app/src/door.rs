//! The agent's door, as the runner serves it: hooks and permissions are the runner's own; the tools are the daemon's, asked
//! with `runner-wire` under the call's id, so that a call repeated by the agent changes nothing twice.
//!
//! The runner reads no role and no setting, and writes no login or key: the daemon puts what it knows into the command.

use std::sync::Arc;

use futures::future::BoxFuture;
use runner_wire::wire::{
    ChildClosed, ChildOpened, ChildStopped, CloseChild, OpenChild, Seats, SendMessage, Sent,
    StopChild,
};
use runner_wire::{AskError, RunnerAsks};
use seat_ports::{
    AskAnswer, CallId, DoorError, DoorKeeper, MessageId, SeatInfo, SeatName, Tool, ToolAnswer, Way,
};

use crate::say;

pub struct RunnerDoor {
    asks: Arc<dyn RunnerAsks>,
}

impl RunnerDoor {
    pub fn new(asks: Arc<dyn RunnerAsks>) -> RunnerDoor {
        RunnerDoor { asks }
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
    /// A hook's report. The runner has nothing to add to what the program printed itself.
    fn report(
        &self,
        _: CallId,
        _: String,
        _: Vec<u8>,
    ) -> BoxFuture<'_, Result<Vec<u8>, DoorError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    /// [inferred] A permission is not asked of anybody yet (the asks are their own unit): it is denied, and says so.
    fn ask(&self, _: CallId, _: String, _: Vec<u8>) -> BoxFuture<'_, Result<AskAnswer, DoorError>> {
        Box::pin(async {
            Ok(AskAnswer::Denied {
                why: "no one can be asked for a permission yet".to_owned(),
            })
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
                    Ok(ChildOpened { seat }) => ToolAnswer::Launched {
                        seat: SeatName::from(seat),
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
                Tool::ListSeats => match refused(self.asks.list_seats().await)? {
                    Ok(Seats { seats }) => ToolAnswer::Seats(
                        seats
                            .into_iter()
                            .map(|s| SeatInfo {
                                name: SeatName::from(s.name),
                                role: s.role,
                                orchestrator: s.orchestrator,
                                state: s.state,
                            })
                            .collect(),
                    ),
                    Err(refusal) => refusal,
                },
                Tool::StopChild { seat } => match refused(
                    self.asks
                        .stop_child(
                            call,
                            StopChild {
                                seat: seat.to_string(),
                            },
                        )
                        .await,
                )? {
                    Ok(ChildStopped { seat }) => ToolAnswer::Stopped {
                        seat: SeatName::from(seat),
                    },
                    Err(refusal) => refusal,
                },
                Tool::CloseChild { seat } => match refused(
                    self.asks
                        .close_child(
                            call,
                            CloseChild {
                                seat: seat.to_string(),
                            },
                        )
                        .await,
                )? {
                    Ok(ChildClosed { seat }) => ToolAnswer::Closed {
                        seat: SeatName::from(seat),
                    },
                    Err(refusal) => refusal,
                },
            })
        })
    }
}
