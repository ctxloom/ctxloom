//! The agent's service, over the run's door keeper. It judges nothing of who calls: a call that got
//! here carried the run's key, and the keeper is the run's own.

use std::sync::Arc;

use door_proto::agent::v1 as wire;
use door_proto::agent::v1::agent_door_server::AgentDoor;
use seat_ports::{
    AskAnswer, CallId, DoorError, DoorKeeper, SeatInfo, SeatName, Tool, ToolAnswer, Way,
};
use tonic::{Request, Response, Status};

use crate::error::BadCall;

pub(crate) struct Door {
    keeper: Arc<dyn DoorKeeper>,
}

impl Door {
    pub(crate) fn new(keeper: Arc<dyn DoorKeeper>) -> Self {
        Self { keeper }
    }
}

/// The keeper could not answer now: the client repeats the call under the same id.
fn unavailable(error: &DoorError) -> Status {
    Status::unavailable(error.to_string())
}

fn call_id(id: String) -> Result<CallId, BadCall> {
    if id.is_empty() {
        Err(BadCall::MissingCallId)
    } else {
        Ok(CallId::from(id))
    }
}

fn required(value: String, field: &'static str) -> Result<String, BadCall> {
    if value.is_empty() {
        Err(BadCall::MissingField { field })
    } else {
        Ok(value)
    }
}

/// An unspecified way is a wake, the gentlest.
pub(crate) fn way(value: i32) -> Result<Way, BadCall> {
    match wire::Way::try_from(value) {
        Ok(wire::Way::Unspecified | wire::Way::Wake) => Ok(Way::Wake),
        Ok(wire::Way::Steer) => Ok(Way::Steer),
        Ok(wire::Way::Urgent) => Ok(Way::Urgent),
        Ok(wire::Way::Interrupt) => Ok(Way::Interrupt),
        Err(_) => Err(BadCall::UnknownWay { value }),
    }
}

fn tool(request: wire::tool_request::Tool) -> Result<Tool, BadCall> {
    use wire::tool_request::Tool as Asked;
    Ok(match request {
        Asked::LaunchChild(l) => Tool::LaunchChild {
            role: required(l.role, "role")?,
            task: l.task,
            directory: l.directory,
        },
        Asked::SendMessage(m) => Tool::SendMessage {
            to: SeatName::from(required(m.to, "to")?),
            text: required(m.text, "text")?,
            way: way(m.way)?,
        },
        Asked::ListSeats(_) => Tool::ListSeats,
        Asked::StopChild(s) => Tool::StopChild {
            seat: SeatName::from(required(s.seat, "seat")?),
        },
        Asked::ClearChild(c) => Tool::ClearChild {
            seat: SeatName::from(required(c.seat, "seat")?),
        },
        Asked::CloseChild(c) => Tool::CloseChild {
            seat: SeatName::from(required(c.seat, "seat")?),
            with_children: c.with_children,
        },
    })
}

fn answer(done: ToolAnswer) -> wire::ToolAnswer {
    use wire::tool_answer::{Answer, Cleared, Closed, Launched, Refused, Sent, Stopped};
    let answer = match done {
        ToolAnswer::Launched { seat } => Answer::Launched(Launched {
            seat: seat.to_string(),
        }),
        ToolAnswer::Sent { message } => Answer::Sent(Sent {
            message_id: message.to_string(),
        }),
        ToolAnswer::Seats(seats) => Answer::Seats(wire::Seats {
            seats: seats.into_iter().map(seat).collect(),
        }),
        ToolAnswer::Refused { why, what_to_do } => Answer::Refused(Refused { why, what_to_do }),
        ToolAnswer::Stopped { seat } => Answer::Stopped(Stopped {
            seat: seat.to_string(),
        }),
        ToolAnswer::Cleared { seat, waits } => Answer::Cleared(Cleared {
            seat: seat.to_string(),
            waits,
        }),
        ToolAnswer::Closed {
            seat,
            children,
            kept,
        } => Answer::Closed(Closed {
            seat: seat.to_string(),
            children: children.iter().map(ToString::to_string).collect(),
            kept: kept
                .into_iter()
                .map(|k| wire::tool_answer::KeptTree {
                    seat: k.seat.to_string(),
                    folder: k.folder,
                    ignored: k.ignored,
                    not_removed_why: k.not_removed_why.unwrap_or_default(),
                })
                .collect(),
        }),
    };
    wire::ToolAnswer {
        answer: Some(answer),
    }
}

fn seat(info: SeatInfo) -> wire::Seat {
    wire::Seat {
        name: info.name.to_string(),
        role: info.role,
        orchestrator: info.orchestrator,
        state: info.state,
    }
}

#[tonic::async_trait]
impl AgentDoor for Door {
    async fn report(
        &self,
        request: Request<wire::ReportRequest>,
    ) -> Result<Response<wire::ReportAnswer>, Status> {
        let r = request.into_inner();
        let call = call_id(r.call_id)?;
        let event = required(r.event, "event")?;
        let output = self
            .keeper
            .report(call, event, r.input)
            .await
            .map_err(|e| unavailable(&e))?;
        Ok(Response::new(wire::ReportAnswer { output }))
    }

    async fn ask_permission(
        &self,
        request: Request<wire::AskRequest>,
    ) -> Result<Response<wire::AskAnswer>, Status> {
        use wire::ask_answer::{Allowed, Answer, Denied};
        let r = request.into_inner();
        let call = call_id(r.call_id)?;
        let tool = required(r.tool, "tool")?;
        let answered = self
            .keeper
            .ask(call, tool, r.input, r.options)
            .await
            .map_err(|e| unavailable(&e))?;
        let answer = match answered {
            AskAnswer::Allowed { input, option } => Answer::Allowed(Allowed { input, option }),
            AskAnswer::Denied { why } => Answer::Denied(Denied { why }),
        };
        Ok(Response::new(wire::AskAnswer {
            answer: Some(answer),
        }))
    }

    async fn use_tool(
        &self,
        request: Request<wire::ToolRequest>,
    ) -> Result<Response<wire::ToolAnswer>, Status> {
        let r = request.into_inner();
        let call = call_id(r.call_id)?;
        let asked = tool(r.tool.ok_or(BadCall::MissingField { field: "tool" })?)?;
        let done = self
            .keeper
            .tool(call, asked)
            .await
            .map_err(|e| unavailable(&e))?;
        Ok(Response::new(answer(done)))
    }
}
