//! ctxloom's own service of the runners' door: a runner asks, the daemon answers by the rule of `runner-wire`. Who asks is the key's:
//! the worker the key names, never the words of the request. A request that names another worker is refused, bare.

use std::sync::Arc;

use runner_wire::wire::runner_door_server::{RunnerDoor, RunnerDoorServer};
use runner_wire::wire::{Answer, Request};
use runner_wire::DaemonAnswers;
use tonic::{Code, Response, Status};

use crate::keys::RunCaller;

/// The most a message of this service may be: a run's guidance and a finished turn's text cross it whole.
pub const MAX_MESSAGE: usize = 64 * 1024 * 1024;

/// The service, over what the daemon answers.
pub struct Questions {
    daemon: Arc<dyn DaemonAnswers>,
}

/// The service, made to be added to the runners' door.
pub fn questions(daemon: Arc<dyn DaemonAnswers>) -> RunnerDoorServer<Questions> {
    RunnerDoorServer::new(Questions { daemon })
        .max_decoding_message_size(MAX_MESSAGE)
        .max_encoding_message_size(MAX_MESSAGE)
}

#[tonic::async_trait]
impl RunnerDoor for Questions {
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
        request.worker = caller.worker;
        Ok(Response::new(
            runner_wire::answer(self.daemon.as_ref(), request).await,
        ))
    }
}
