//! The daemon's projectors behind one service: the call's header names the projector, and the call goes to that one's handler.

use std::collections::BTreeMap;
use std::sync::Arc;

use angzarr_embedded::angzarr_router::cpb::{
    projector_service_grpc::Server, projector_service_server::ProjectorService, EventCall,
    ProjectRequest, ProjectResponse,
};
use coded_diagnostic::Diagnostic as _;
use tonic::{Code, Request, Response, Status, Streaming};

use crate::error::RunnerDoorError;

/// The handlers by the name that a call carries.
pub(crate) struct Routed {
    by_name: BTreeMap<String, Arc<HandlerOf>>,
}

/// A handler of the daemon's, which a call is given to as the run whose key it carries.
pub(crate) type HandlerOf = dyn angzarr_embedded::angzarr_router::cpb::ProjectorService;

/// A handler that takes what is delivered for one run only: the key names the run, and the events of another run are refused. Without it
/// any runner could write another's rows.
struct OfRun {
    inner: Arc<HandlerOf>,
    /// The root of the stream of the run whose key made the call.
    root: Vec<u8>,
}

impl angzarr_embedded::angzarr_router::cpb::ProjectorService for OfRun {
    fn project<'a>(
        &'a self,
        request: &'a EventCall,
        deadline: angzarr_embedded::Deadline,
    ) -> angzarr_embedded::BoxFuture<
        'a,
        Result<ProjectResponse, angzarr_embedded::angzarr_router::error::CodedError>,
    > {
        let about = request.cover.root.as_ref().map(|root| root.value.to_vec());
        if about.as_deref() != Some(self.root.as_slice()) {
            return Box::pin(std::future::ready(Err(
                angzarr_embedded::angzarr_router::error::CodedError::new(
                    angzarr_embedded::angzarr_proto::google::rpc::Code::PermissionDenied,
                    "runner-door-not-your-run",
                    [],
                ),
            )));
        }
        self.inner.project(request, deadline)
    }
}

impl Routed {
    pub(crate) fn new(by_name: BTreeMap<String, Arc<HandlerOf>>) -> Routed {
        Routed { by_name }
    }
}

#[tonic::async_trait]
impl ProjectorService for Routed {
    /// The stream of answers that angzarr's own server makes: one for each event of the delivery, in order.
    type ProjectStream = <Server<HandlerOf> as ProjectorService>::ProjectStream;

    async fn project(
        &self,
        request: Request<Streaming<ProjectRequest>>,
    ) -> Result<Response<Self::ProjectStream>, Status> {
        let name = request
            .metadata()
            .get(runner_wire::PROJECTOR_HEADER)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        // The key says which run calls: what is delivered is about that run and no other.
        let root = request
            .extensions()
            .get::<crate::keys::RunCaller>()
            .map(|caller| worker_rules::run_root(&caller.run).to_vec());
        match (self.by_name.get(&name), root) {
            (Some(handler), Some(root)) => {
                let checked: Arc<HandlerOf> = Arc::new(OfRun {
                    inner: Arc::clone(handler),
                    root,
                });
                Server(checked).project(request).await
            }
            (Some(_), None) => Err(Status::new(Code::Unauthenticated, "runner-door-no-key")),
            (None, _) => {
                let refusal = RunnerDoorError::UnknownProjector { name };
                Err(Status::new(Code::NotFound, refusal.code()))
            }
        }
    }
}

#[cfg(test)]
#[path = "projectors.test.rs"]
mod tests;
