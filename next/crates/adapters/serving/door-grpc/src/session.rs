//! The person's service for the sessions of the new core, over the daemon's keeper of them. It judges nothing of who calls: a call that got
//! here carried the person's key.

use std::path::PathBuf;
use std::sync::Arc;

use door_proto::sessiondoor::v1 as wire;
use door_proto::sessiondoor::v1::session_door_server::{SessionDoor, SessionDoorServer};
use futures::StreamExt as _;
use tonic::{Request, Response, Status};
use worker_ports::{CallId, OpenSession, SessionKeeper, SessionRefusal};

use crate::error::BadCall;

/// The service, made to be added to the person's server.
pub fn session_door(keeper: Arc<dyn SessionKeeper>) -> SessionDoorServer<SessionService> {
    SessionDoorServer::new(SessionService { keeper })
        .max_decoding_message_size(door_proto::MAX_MESSAGE)
        .max_encoding_message_size(door_proto::MAX_MESSAGE)
}

pub struct SessionService {
    keeper: Arc<dyn SessionKeeper>,
}

fn required(value: String, field: &'static str) -> Result<String, BadCall> {
    if value.is_empty() {
        Err(BadCall::MissingField { field })
    } else {
        Ok(value)
    }
}

/// What a refusal says on the wire.
pub fn refusal(refusal: SessionRefusal) -> wire::Refused {
    match refusal {
        SessionRefusal::NoSuchRole { role, roles } => wire::Refused {
            code: "no-such-role".to_owned(),
            role,
            roles,
            detail: String::new(),
        },
        SessionRefusal::Refused { code, detail } => wire::Refused {
            code,
            role: String::new(),
            roles: Vec::new(),
            detail,
        },
        SessionRefusal::Unavailable { .. } => wire::Refused::default(),
    }
}

#[tonic::async_trait]
impl SessionDoor for SessionService {
    type FollowSessionStream =
        std::pin::Pin<Box<dyn futures::Stream<Item = Result<wire::SessionRow, Status>> + Send>>;

    async fn follow_session(
        &self,
        request: Request<wire::FollowSessionRequest>,
    ) -> Result<Response<Self::FollowSessionStream>, Status> {
        let session = required(request.into_inner().session, "session")?;
        let rows = self.keeper.follow(session).map(|row| {
            // A list that cannot be read is said as the daemon's own failure: the client does not follow again for it.
            let row = row.map_err(Status::internal)?;
            Ok(wire::SessionRow {
                session: row.session,
                run: row.run,
                state: row.state,
                why: row.why,
                detail: row.detail,
                advice: row.advice,
            })
        });
        Ok(Response::new(Box::pin(rows)))
    }

    async fn open_session(
        &self,
        request: Request<wire::OpenSessionRequest>,
    ) -> Result<Response<wire::OpenSessionAnswer>, Status> {
        use wire::open_session_answer::Answer;
        let r = request.into_inner();
        if r.call_id.is_empty() {
            return Err(BadCall::MissingCallId.into());
        }
        // A request that cannot arrive whole is a request written wrongly: nothing is opened, and another text is the remedy.
        if r.text.len() > door_proto::TEXT_LIMIT {
            return Ok(Response::new(wire::OpenSessionAnswer {
                answer: Some(Answer::Refused(wire::Refused {
                    code: "too-large".to_owned(),
                    role: String::new(),
                    roles: Vec::new(),
                    detail: format!("{} {}", r.text.len(), door_proto::TEXT_LIMIT),
                })),
            }));
        }
        let asked = OpenSession {
            role: required(r.role, "role")?,
            directory: PathBuf::from(required(r.directory, "directory")?),
            text: required(r.text, "text")?,
            degraded: r.degraded,
        };
        let answer = match self
            .keeper
            .open_session(CallId::from(r.call_id), asked)
            .await
        {
            Ok(opened) => Answer::Opened(wire::Opened {
                session: opened.session,
                run: opened.run,
                record: opened.record.display().to_string(),
                notes: opened.notes,
            }),
            Err(SessionRefusal::Unavailable { why }) => return Err(Status::unavailable(why)),
            Err(other) => Answer::Refused(refusal(other)),
        };
        Ok(Response::new(wire::OpenSessionAnswer {
            answer: Some(answer),
        }))
    }
}

#[cfg(test)]
#[path = "session.test.rs"]
mod tests;
