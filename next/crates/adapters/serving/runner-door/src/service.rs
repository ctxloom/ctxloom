//! ctxloom's own service of the runners' door: a runner asks, the daemon answers by the rule of `runner-wire`. Who asks is the key's:
//! the worker the key names, never the words of the request. A request that names another worker is refused, bare.

use std::sync::Arc;

use runner_wire::wire::request::Ask;
use runner_wire::wire::runner_door_server::{RunnerDoor, RunnerDoorServer};
use runner_wire::wire::{Answer, Chunk, Request};
use runner_wire::DaemonAnswers;
use tonic::{Code, Response, Status};

use crate::attach::Attached;
use crate::keys::RunCaller;

pub use runner_wire::MAX_MESSAGE;

/// The service, over what the daemon answers.
pub struct Questions {
    daemon: Arc<dyn DaemonAnswers>,
    attached: Attached,
}

/// The service, made to be added to the runners' door.
pub fn questions(
    daemon: Arc<dyn DaemonAnswers>,
    attached: Attached,
) -> RunnerDoorServer<Questions> {
    RunnerDoorServer::new(Questions { daemon, attached })
        .max_decoding_message_size(MAX_MESSAGE)
        .max_encoding_message_size(MAX_MESSAGE)
}

#[tonic::async_trait]
impl RunnerDoor for Questions {
    type AttachStream =
        std::pin::Pin<Box<dyn futures::Stream<Item = Result<Chunk, Status>> + Send>>;

    async fn attach(
        &self,
        request: tonic::Request<tonic::Streaming<Chunk>>,
    ) -> Result<Response<Self::AttachStream>, Status> {
        // The worker is the key's: the stream says nothing of it.
        let caller = request
            .extensions()
            .get::<RunCaller>()
            .cloned()
            .ok_or_else(|| Status::new(Code::Unauthenticated, ""))?;
        let outbound =
            self.attached
                .attach(caller.attached_as(), &caller.run, request.into_inner());
        Ok(Response::new(Box::pin(outbound)))
    }

    async fn ask(&self, request: tonic::Request<Request>) -> Result<Response<Answer>, Status> {
        // The gate that stands before every service has put who is called into the request; a request that reaches here without it
        // did not pass the gate, and is refused as one that carried no key.
        let caller = request
            .extensions()
            .get::<RunCaller>()
            .cloned()
            .ok_or_else(|| Status::new(Code::Unauthenticated, ""))?;
        let mut request = request.into_inner();
        if request.worker != caller.worker {
            return Err(Status::new(Code::PermissionDenied, ""));
        }
        // A key is of one run: a question about another run (an older one of the same worker) is refused as one of another worker is. A
        // runner asks only of its own run: what to start for it, its text, its damaged record, its end that was not recorded.
        let named = match &request.ask {
            Some(Ask::WhatToStart(a)) => Some(&a.run),
            Some(Ask::Text(a)) => Some(&a.run),
            Some(Ask::RecordDamaged(a)) => Some(&a.run),
            Some(Ask::RunEndedUnrecorded(a)) => Some(&a.run),
            _ => None,
        };
        if named.is_some_and(|run| *run != caller.run) {
            return Err(Status::new(Code::PermissionDenied, ""));
        }
        request.worker = caller.worker;
        Ok(Response::new(
            runner_wire::answer(self.daemon.as_ref(), request).await,
        ))
    }
}
