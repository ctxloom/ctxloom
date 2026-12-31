//! The daemon as the handler of a projector that runs in the runner's coordinator: angzarr's `ProjectorService` of the runner's own
//! application (`Registry::described_projector`), called over the runners' door like the runner's other calls, as the worker its run's
//! key names. The runner's application keeps the handler's position, in the run's own store, and hands it each event of the run in
//! order, apart from the call that committed it.
//!
//! The daemon is looked up for each call, by the record of the run (see [`crate::link`]). A daemon that cannot be reached is
//! `ANGZARR_REASON_HANDLER_UNAVAILABLE` under the transport's cause, the kind that angzarr tries again.

use std::path::PathBuf;
use std::sync::Arc;

use angzarr_embedded::angzarr_proto_transport_distributed::BearerInterceptor;
use angzarr_embedded::angzarr_router::cpb::{
    projector_service_client::ProjectorServiceClient, projector_service_grpc, EventCall,
    ProjectResponse, ProjectorService,
};
use angzarr_embedded::{BoxFuture, CodedError, Deadline};
use angzarr_embedded_host::TokioTime;
use angzarr_proto_status::call::{unavailable, Logic, TRANSPORT};
use file_system::Fs;
use runner_wire::MAX_MESSAGE;

use crate::link::Link;

/// The bearer, and the name of the projector that the call is for.
#[derive(Clone)]
struct Naming {
    bearer: BearerInterceptor,
    name: tonic::metadata::MetadataValue<tonic::metadata::Ascii>,
}

impl tonic::service::Interceptor for Naming {
    fn call(
        &mut self,
        mut request: tonic::Request<()>,
    ) -> Result<tonic::Request<()>, tonic::Status> {
        request
            .metadata_mut()
            .insert(runner_wire::PROJECTOR_HEADER, self.name.clone());
        self.bearer.call(request)
    }
}

/// The runner's way to the daemon's projector.
#[derive(Clone)]
pub struct GrpcProjector {
    name: String,
    link: Arc<Link>,
}

impl GrpcProjector {
    /// The projector `name` of the application, handled by the daemon as `worker`, by the record of its run at `record`.
    pub fn new(
        fs: Arc<dyn Fs>,
        record: PathBuf,
        worker: impl Into<String>,
        name: impl Into<String>,
    ) -> GrpcProjector {
        GrpcProjector {
            name: name.into(),
            link: Arc::new(Link::new(fs, record, (worker.into(), String::new()))),
        }
    }
}

impl GrpcProjector {
    /// As [`GrpcProjector::new`], for a run of the new core, which has a session and, for a one-off request, no worker.
    pub fn for_session(
        fs: Arc<dyn Fs>,
        record: PathBuf,
        session: impl Into<String>,
        name: impl Into<String>,
    ) -> GrpcProjector {
        GrpcProjector {
            name: name.into(),
            link: Arc::new(Link::new(fs, record, (String::new(), session.into()))),
        }
    }
}

impl std::fmt::Debug for GrpcProjector {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GrpcProjector")
            .field("name", &self.name)
            .finish()
    }
}

impl ProjectorService for GrpcProjector {
    fn project<'a>(
        &'a self,
        request: &'a EventCall,
        deadline: Deadline,
    ) -> BoxFuture<'a, Result<ProjectResponse, CodedError>> {
        Box::pin(async move {
            let away = || unavailable(Logic::Component(&self.name), TRANSPORT);
            let (channel, key) = self.link.channel().await.map_err(|_| away())?;
            let bearer = BearerInterceptor::new(&key.to_text()).map_err(|_| away())?;
            let name: tonic::metadata::MetadataValue<tonic::metadata::Ascii> =
                self.name.parse().map_err(|_| away())?;
            let bearer = Naming { bearer, name };
            let client = projector_service_grpc::Client::new(
                self.name.clone(),
                ProjectorServiceClient::with_interceptor(channel, bearer)
                    .max_decoding_message_size(MAX_MESSAGE)
                    .max_encoding_message_size(MAX_MESSAGE),
                Arc::new(TokioTime::new()),
            );
            match client.project(request, deadline).await {
                Err(error)
                    if error.code
                        == angzarr_embedded::angzarr_proto::google::rpc::Code::Unauthenticated =>
                {
                    self.link.forget();
                    Err(away())
                }
                Err(error) if angzarr_embedded_host::is_retryable(&error) => {
                    self.link.forget();
                    Err(error)
                }
                other => other,
            }
        })
    }
}
