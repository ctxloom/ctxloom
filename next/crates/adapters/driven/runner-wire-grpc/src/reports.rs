//! The runner's reports to its worker: angzarr's `CommandHandlerCoordinatorService` of the worker's aggregate, which is the daemon's, reached
//! over the runners' door. The runner's application sends the facts of its policy through it (`Registry::remote`), and angzarr holds what
//! cannot be sent and sends it again.
//!
//! The daemon is looked up for each call, by the record of the run (see [`crate::link`]): a daemon started again has another address.
//! What did not reach it is `ANGZARR_REASON_HANDLER_UNAVAILABLE`, the kind that angzarr holds and tries again with growing pauses, and
//! leaves no dead letter however long the daemon is away: the connection gives up sooner than the call is waited for, so that a daemon that
//! is away is not a try of the report that is counted. A key that the door refuses (the record is older than the daemon's) is the same
//! thing: the record is read again at the next try.

use std::path::PathBuf;
use std::sync::Arc;

use angzarr_embedded::angzarr_proto_transport_distributed::v1::command_handler_coordinator_service_client::CommandHandlerCoordinatorServiceClient;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::{
    Accepted, AcceptedSync, CommandResult, CommandSyncResult, HandleSyncRequest, RecordSyncRequest,
};
use angzarr_embedded::angzarr_proto_transport_distributed::BearerInterceptor;
use angzarr_embedded::v1::{CommandBook, ReferenceBook};
use angzarr_embedded::{BoxFuture, CodedError, CommandHandlerCoordinatorService, Deadline};
use angzarr_embedded_host::{RemoteCoordinator, TokioTime};
use angzarr_proto_status::call::{unavailable, TRANSPORT};
use file_system::Fs;
use runner_wire::MAX_MESSAGE;

use crate::link::Link;

/// The aggregate whose coordinator this is.
const WORKER: &str = "worker";

/// The runner's way to the coordinator of the daemon's workers.
#[derive(Clone)]
pub struct GrpcReports {
    link: Arc<Link>,
}

impl GrpcReports {
    /// Reports as `worker`, by the record of its run at `record`.
    pub fn new(fs: Arc<dyn Fs>, record: PathBuf, worker: impl Into<String>) -> GrpcReports {
        GrpcReports {
            link: Arc::new(Link::new(fs, record, worker.into())),
        }
    }

    /// The coordinator as the record says it is now, or why it cannot be reached now (a daemon that will be back).
    async fn coordinator(
        &self,
    ) -> Result<
        RemoteCoordinator<
            tonic::service::interceptor::InterceptedService<
                tonic::transport::Channel,
                BearerInterceptor,
            >,
        >,
        CodedError,
    > {
        // The cause is the transport's: a target that could not be reached is held and tried again (no dead letter); any other cause of
        // the same reason is a failure of the event that was given to it.
        let away = |_why: &str| unavailable(WORKER, TRANSPORT);
        let (channel, key) = self
            .link
            .channel()
            .await
            .map_err(|e| away(&e.to_string()))?;
        let bearer = BearerInterceptor::new(&key.to_text()).map_err(|_| away("the key"))?;
        let client = CommandHandlerCoordinatorServiceClient::with_interceptor(channel, bearer)
            .max_decoding_message_size(MAX_MESSAGE)
            .max_encoding_message_size(MAX_MESSAGE);
        Ok(RemoteCoordinator::new(
            WORKER,
            client,
            Arc::new(TokioTime::new()),
        ))
    }

    /// What came of a call: a refused key is a daemon that is not the one the record was written for, which is back at the next try.
    fn judged<T>(&self, answered: Result<T, CodedError>) -> Result<T, CodedError> {
        match answered {
            Err(error)
                if error.code
                    == angzarr_embedded::angzarr_proto::google::rpc::Code::Unauthenticated =>
            {
                self.link.forget();
                Err(unavailable(WORKER, TRANSPORT))
            }
            Err(error) if angzarr_embedded_host::is_retryable(&error) => {
                self.link.forget();
                Err(error)
            }
            other => other,
        }
    }
}

impl std::fmt::Debug for GrpcReports {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GrpcReports")
            .field("record", &self.link.record())
            .finish()
    }
}

impl CommandHandlerCoordinatorService for GrpcReports {
    fn handle<'a>(
        &'a self,
        book: &'a CommandBook,
        deadline: Deadline,
    ) -> BoxFuture<'a, Result<CommandResult, CodedError>> {
        Box::pin(async move {
            let port = self.coordinator().await?;
            self.judged(port.handle(book, deadline).await)
        })
    }

    fn handle_sync<'a>(
        &'a self,
        request: &'a HandleSyncRequest,
        deadline: Deadline,
    ) -> BoxFuture<'a, Result<CommandSyncResult, CodedError>> {
        Box::pin(async move {
            let port = self.coordinator().await?;
            self.judged(port.handle_sync(request, deadline).await)
        })
    }

    fn record<'a>(
        &'a self,
        book: &'a ReferenceBook,
        deadline: Deadline,
    ) -> BoxFuture<'a, Result<Accepted, CodedError>> {
        Box::pin(async move {
            let port = self.coordinator().await?;
            self.judged(port.record(book, deadline).await)
        })
    }

    fn record_sync<'a>(
        &'a self,
        request: &'a RecordSyncRequest,
        deadline: Deadline,
    ) -> BoxFuture<'a, Result<AcceptedSync, CodedError>> {
        Box::pin(async move {
            let port = self.coordinator().await?;
            self.judged(port.record_sync(request, deadline).await)
        })
    }
}
