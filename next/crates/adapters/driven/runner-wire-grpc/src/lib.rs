//! The runner's end of the runners' door: its questions to the daemon over gRPC, as the one worker its run's key names.
//!
//! - **The record is read anew for each attempt** (`runner_wire::DoorRecord`, a file the daemon writes for each run that lives). A daemon
//!   that was started again has another port, another certificate and, for a run that lives, the same key: the record holds the new
//!   ones, so a runner that asks again finds it. A channel is kept while the record stays as it was, and made again when it changes or
//!   breaks.
//! - **Nothing is given up.** A daemon that is away, a record that is not there yet, a key that is refused (the record is older than
//!   the daemon's) are all [`AskError`]s of the kind that the asker repeats under the same call id.
//! - **A call is bounded** by `within` (half a minute unless set), and says [`AskError::NoAnswer`] then; a late answer is dropped.
//! - **The key is never shown**: not in an error, a log or a `Debug`.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use file_system::Fs;
use futures::future::BoxFuture;
use local_dial::{pinned_channel, BearerInterceptor};
use local_record::Keepalive;
use runner_wire::wire::runner_door_client::RunnerDoorClient;
use runner_wire::wire::{self, request::Ask};
use runner_wire::{
    expect, outcome_of, request, AskError, DoorRecord, RunnerAsks, ToStart, ANSWER_WITHIN,
    MAX_MESSAGE,
};
use tonic::service::interceptor::InterceptedService;
use tonic::transport::Channel;
use tonic::Code;

/// How long a connection to the door may take to make. [inferred]
const CONNECT_WITHIN: Duration = Duration::from_secs(5);

/// How a connection that stops answering without closing is found: every few seconds, idle or not. [inferred]
const KEEPALIVE: Duration = Duration::from_secs(5);

type Client = RunnerDoorClient<InterceptedService<Channel, BearerInterceptor>>;

/// A channel kept for the record it was made from.
struct Kept {
    endpoint: String,
    cert: Vec<u8>,
    key: [u8; 32],
    client: Client,
}

/// The runner's end: asks as `worker`, by the record at `record`.
pub struct GrpcAsks {
    fs: Arc<dyn Fs>,
    record: PathBuf,
    worker: String,
    within: Duration,
    kept: Mutex<Option<Kept>>,
}

impl GrpcAsks {
    /// Asks as `worker`, by the record of its run at `record`, waiting [`ANSWER_WITHIN`] for each answer.
    pub fn new(fs: Arc<dyn Fs>, record: PathBuf, worker: impl Into<String>) -> GrpcAsks {
        GrpcAsks {
            fs,
            record,
            worker: worker.into(),
            within: ANSWER_WITHIN,
            kept: Mutex::new(None),
        }
    }

    /// Waits `within` for an answer.
    #[must_use]
    pub fn within(mut self, within: Duration) -> GrpcAsks {
        self.within = within;
        self
    }

    fn kept(&self) -> std::sync::MutexGuard<'_, Option<Kept>> {
        self.kept.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The record as it is now: none (the daemon has not written it, or it is cut) is the daemon being away.
    fn read(&self) -> Result<DoorRecord, AskError> {
        let bytes = self
            .fs
            .read(&self.record)
            .map_err(|_| AskError::DaemonAway)?;
        let record = DoorRecord::decode(&bytes).ok_or(AskError::DaemonAway)?;
        if record.worker != self.worker {
            return Err(AskError::Connection {
                why: "the record of the run's door names another worker".to_owned(),
            });
        }
        Ok(record)
    }

    /// The client for the record as it is now: the one kept while the record is the same, a new one when it changed.
    async fn client(&self) -> Result<Client, AskError> {
        let record = self.read()?;
        let key = *record.key.as_bytes();
        if let Some(kept) = self.kept().as_ref() {
            if kept.endpoint == record.endpoint && kept.cert == record.cert.der() && kept.key == key
            {
                return Ok(kept.client.clone());
            }
        }
        let channel = pinned_channel(
            &record.endpoint,
            &record.cert,
            CONNECT_WITHIN,
            Keepalive::new(KEEPALIVE, KEEPALIVE),
        )
        .await
        .map_err(|_| AskError::DaemonAway)?;
        let client =
            RunnerDoorClient::with_interceptor(channel, BearerInterceptor::new(&record.key))
                .max_decoding_message_size(MAX_MESSAGE)
                .max_encoding_message_size(MAX_MESSAGE);
        *self.kept() = Some(Kept {
            endpoint: record.endpoint,
            cert: record.cert.der().to_vec(),
            key,
            client: client.clone(),
        });
        Ok(client)
    }

    /// The daemon's answer to a request, whole, whatever it says.
    async fn exchange(&self, request: wire::Request) -> Result<wire::Answer, AskError> {
        let mut client = self.client().await?;
        let sent = tokio::time::timeout(self.within, client.ask(request)).await;
        match sent {
            Err(_) => Err(AskError::NoAnswer {
                within: self.within,
            }),
            Ok(Ok(answer)) => Ok(answer.into_inner()),
            Ok(Err(status)) => {
                // A connection that failed is made again at the next attempt, from the record as it is then.
                *self.kept() = None;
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
        outcome_of(self.exchange(request(&self.worker, call, ask)).await?)
    }
}

impl std::fmt::Debug for GrpcAsks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GrpcAsks")
            .field("worker", &self.worker)
            .field("record", &self.record)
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
                    &self.worker,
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
