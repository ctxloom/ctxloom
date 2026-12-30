//! The runner's end of the runners' door: its questions to the daemon over gRPC, as the one worker its run's key names, and the facts of
//! its reports through angzarr's `Record` on the same door.
//!
//! - **The record is read anew for each attempt** (`runner_wire::DoorRecord`, a file the daemon writes for each run that lives). A daemon
//!   that was started again has another port, another certificate and, for a run that lives, the same key: the record holds the new
//!   ones, so a runner that asks again finds it. A channel is kept while the record stays as it was, and made again when it changes or
//!   breaks.
//! - **Nothing is given up.** A daemon that is away, a record that is not there yet, a key that is refused (the record is older than
//!   the daemon's) are all of the kind that the asker repeats ([`AskError`]; for a report, a failure angzarr holds and tries again).
//! - **A call is bounded** by `within` (half a minute unless set), and says [`AskError::NoAnswer`] then; a late answer is dropped.
//! - **The key is never shown**: not in an error, a log or a `Debug`.

mod attach;
mod link;
mod projections;
mod reports;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use file_system::Fs;
use futures::future::BoxFuture;
use local_dial::BearerInterceptor;
use runner_wire::wire::runner_door_client::RunnerDoorClient;
use runner_wire::wire::{self, request::Ask};
use runner_wire::{
    expect, outcome_of, request, AskError, RunnerAsks, ToStart, ANSWER_WITHIN, MAX_MESSAGE,
};
use tonic::Code;

use link::Link;

pub use projections::GrpcProjector;
pub use reports::GrpcReports;

/// The runner's end: asks as `worker`, by the record at `record`.
pub struct GrpcAsks {
    link: Link,
    within: Duration,
}

impl GrpcAsks {
    /// Asks as `worker`, by the record of its run at `record`, waiting [`ANSWER_WITHIN`] for each answer.
    pub fn new(fs: Arc<dyn Fs>, record: PathBuf, worker: impl Into<String>) -> GrpcAsks {
        GrpcAsks {
            link: Link::new(fs, record, (worker.into(), String::new())),
            within: ANSWER_WITHIN,
        }
    }

    /// Asks as the run of `session`, which the new core has and which has no worker (a one-off request), by the record at `record`.
    pub fn for_session(fs: Arc<dyn Fs>, record: PathBuf, session: impl Into<String>) -> GrpcAsks {
        GrpcAsks {
            link: Link::new(fs, record, (String::new(), session.into())),
            within: ANSWER_WITHIN,
        }
    }

    /// Waits `within` for an answer.
    #[must_use]
    pub fn within(mut self, within: Duration) -> GrpcAsks {
        self.within = within;
        self
    }

    /// The daemon's answer to a request, whole, whatever it says.
    async fn exchange(&self, request: wire::Request) -> Result<wire::Answer, AskError> {
        let (channel, key) = self.link.channel().await?;
        let mut client = RunnerDoorClient::with_interceptor(channel, BearerInterceptor::new(&key))
            .max_decoding_message_size(MAX_MESSAGE)
            .max_encoding_message_size(MAX_MESSAGE);
        let sent = tokio::time::timeout(self.within, client.ask(request)).await;
        match sent {
            Err(_) => Err(AskError::NoAnswer {
                within: self.within,
            }),
            Ok(Ok(answer)) => Ok(answer.into_inner()),
            Ok(Err(status)) => {
                self.link.forget();
                Err(match status.code() {
                    Code::DeadlineExceeded => AskError::NoAnswer {
                        within: self.within,
                    },
                    Code::Unavailable | Code::Cancelled => AskError::DaemonAway,
                    Code::Unauthenticated | Code::PermissionDenied => AskError::Connection {
                        why: "the door refused the run's key".to_owned(),
                    },
                    other => AskError::Connection {
                        why: format!("the door answered {other:?}"),
                    },
                })
            }
        }
    }

    async fn ask(&self, call: String, ask: Ask) -> Result<wire::answer::Outcome, AskError> {
        outcome_of(
            self.exchange(request(self.link.worker(), call, ask))
                .await?,
        )
    }
}

impl std::fmt::Debug for GrpcAsks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GrpcAsks")
            .field("worker", &self.link.worker())
            .field("record", &self.link.record())
            .finish()
    }
}

impl RunnerAsks for GrpcAsks {
    fn what_to_start(&self, ask: wire::WhatToStart) -> BoxFuture<'_, Result<ToStart, AskError>> {
        Box::pin(
            async move { expect::to_start(self.ask(String::new(), Ask::WhatToStart(ask)).await?) },
        )
    }
    fn open_child(
        &self,
        call: String,
        ask: wire::OpenChild,
    ) -> BoxFuture<'_, Result<wire::ChildOpened, AskError>> {
        Box::pin(async move { expect::child_opened(self.ask(call, Ask::OpenChild(ask)).await?) })
    }
    fn send_message(
        &self,
        call: String,
        ask: wire::SendMessage,
    ) -> BoxFuture<'_, Result<wire::Sent, AskError>> {
        Box::pin(async move { expect::sent(self.ask(call, Ask::SendMessage(ask)).await?) })
    }
    fn stop_child(
        &self,
        call: String,
        ask: wire::StopChild,
    ) -> BoxFuture<'_, Result<wire::ChildStopped, AskError>> {
        Box::pin(async move { expect::child_stopped(self.ask(call, Ask::StopChild(ask)).await?) })
    }
    fn clear_child(
        &self,
        call: String,
        ask: wire::ClearChild,
    ) -> BoxFuture<'_, Result<wire::ChildCleared, AskError>> {
        Box::pin(async move { expect::child_cleared(self.ask(call, Ask::ClearChild(ask)).await?) })
    }
    fn close_child(
        &self,
        call: String,
        ask: wire::CloseChild,
    ) -> BoxFuture<'_, Result<wire::ChildClosed, AskError>> {
        Box::pin(async move { expect::child_closed(self.ask(call, Ask::CloseChild(ask)).await?) })
    }
    fn list_workers(&self) -> BoxFuture<'_, Result<wire::Workers, AskError>> {
        Box::pin(async move {
            expect::workers(
                self.ask(String::new(), Ask::ListWorkers(wire::ListWorkers {}))
                    .await?,
            )
        })
    }
    /// The protocol the daemon speaks, as its answer to a question says: asked of the connection that stands, with the question that
    /// changes and costs nothing.
    fn daemon_protocol(&self) -> BoxFuture<'_, Result<u32, AskError>> {
        Box::pin(async move {
            let answer = self
                .exchange(request(
                    self.link.worker(),
                    String::new(),
                    Ask::ListWorkers(wire::ListWorkers {}),
                ))
                .await?;
            Ok(answer.protocol)
        })
    }
    fn record_damaged(
        &self,
        call: String,
        ask: wire::RecordDamaged,
    ) -> BoxFuture<'_, Result<wire::Told, AskError>> {
        Box::pin(async move { expect::told(self.ask(call, Ask::RecordDamaged(ask)).await?) })
    }
    fn run_ended_unrecorded(
        &self,
        call: String,
        ask: wire::RunEndedUnrecorded,
    ) -> BoxFuture<'_, Result<wire::Told, AskError>> {
        Box::pin(async move { expect::told(self.ask(call, Ask::RunEndedUnrecorded(ask)).await?) })
    }
    fn text(&self, ask: wire::Text) -> BoxFuture<'_, Result<wire::TextHeld, AskError>> {
        Box::pin(async move { expect::text_held(self.ask(String::new(), Ask::Text(ask)).await?) })
    }
}
