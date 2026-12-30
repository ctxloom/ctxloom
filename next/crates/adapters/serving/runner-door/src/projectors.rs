//! The daemon's projectors behind one service: the call's header names the projector, and the call goes to that one's handler.

use std::collections::BTreeMap;
use std::sync::Arc;

use angzarr_embedded::angzarr_router::cpb::{
    projector_service_server::ProjectorService, ProjectRequest, ProjectResponse,
};
use coded_diagnostic::Diagnostic as _;
use tonic::{Code, Request, Response, Status, Streaming};

use crate::error::RunnerDoorError;

/// The handlers by the name that a call carries.
pub(crate) struct Routed {
    by_name: BTreeMap<String, Arc<dyn ProjectorService>>,
}

impl Routed {
    pub(crate) fn new(by_name: BTreeMap<String, Arc<dyn ProjectorService>>) -> Routed {
        Routed { by_name }
    }
}

#[tonic::async_trait]
impl ProjectorService for Routed {
    async fn project(
        &self,
        request: Request<Streaming<ProjectRequest>>,
    ) -> Result<Response<ProjectResponse>, Status> {
        let name = request
            .metadata()
            .get(runner_wire::PROJECTOR_HEADER)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        match self.by_name.get(&name) {
            Some(handler) => handler.project(request).await,
            None => {
                let refusal = RunnerDoorError::UnknownProjector { name };
                Err(Status::new(Code::NotFound, refusal.code()))
            }
        }
    }
}
