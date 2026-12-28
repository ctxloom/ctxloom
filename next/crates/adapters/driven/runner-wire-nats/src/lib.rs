//! The runner's request and the daemon's answer on the NATS connection that `worker-bus` makes (the caller connects; this
//! crate takes a client and never a key).
//!
//! - [`NatsAsks`] is the runner's end: one request, one answer on an inbox of its own, bounded by a limit.
//! - [`serve`] is the daemon's: it answers each request in a task of its own, so that a slow answer holds no other, and it
//!   answers a request it has answered (same worker, same call id) from what it made, or from the work still in flight, so
//!   that a repeat changes nothing twice.
//! - An answer above the bus' limit is sent in numbered chunks ([`runner_wire::frame`]); a request above it is refused.
//! - [`announce`] and [`hear`]: the daemon's notice "I serve, protocol N".
//!
//! The promises are listed in the docs of `runner-wire`; each has a test here against the real `nats-server`.

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_nats::{Client, HeaderMap, StatusCode};
use futures::future::BoxFuture;
use futures::StreamExt as _;
use prost::Message as _;
use runner_wire::wire::{self, request::Ask};
use runner_wire::{
    compatible, expect, frame, limits, outcome_of, request, spoken, AskError, DaemonAnswers,
    Refusal, RunnerAsks, ToStart, ANSWER_WITHIN, ASK_SUBJECT, NOTICE_SUBJECT,
};
use tokio::sync::OnceCell;
use tokio::task::JoinHandle;

/// How many answers of changes the daemon's end remembers, oldest dropped first. [inferred]
const REMEMBERED: usize = 4096;

fn connection(e: impl std::fmt::Display) -> AskError {
    AskError::Connection { why: e.to_string() }
}

fn max_payload(client: &Client) -> usize {
    match client.server_info().max_payload {
        0 => runner_wire::DEFAULT_MAX_PAYLOAD,
        n => n,
    }
}

/// The runner's end: asks as one worker.
pub struct NatsAsks {
    client: Client,
    worker: String,
    within: Duration,
}

impl NatsAsks {
    /// Asks as `worker`, waiting [`ANSWER_WITHIN`] for each answer.
    pub fn new(client: Client, worker: impl Into<String>) -> NatsAsks {
        NatsAsks {
            client,
            worker: worker.into(),
            within: ANSWER_WITHIN,
        }
    }

    /// Waits `within` for an answer.
    #[must_use]
    pub fn within(mut self, within: Duration) -> NatsAsks {
        self.within = within;
        self
    }

    async fn ask(&self, call: String, ask: Ask) -> Result<wire::answer::Outcome, AskError> {
        let bytes = request(&self.worker, call, ask).encode_to_vec();
        outcome_of(self.exchange(bytes).await?)
    }

    /// The daemon's answer to the bytes of a request, whole, whatever it says.
    async fn exchange(&self, bytes: Vec<u8>) -> Result<wire::Answer, AskError> {
        let limit = max_payload(&self.client);
        if bytes.len() > frame::chunk_size(limit) {
            return Err(AskError::TooLarge {
                size: bytes.len() as u64,
                limit: frame::chunk_size(limit) as u64,
            });
        }
        let inbox = self.client.new_inbox();
        let mut inbox_in = self
            .client
            .subscribe(inbox.clone())
            .await
            .map_err(connection)?;
        self.client
            .publish_with_reply(ASK_SUBJECT, inbox, bytes.into())
            .await
            .map_err(connection)?;
        let answer = tokio::time::timeout(self.within, Self::answer(&mut inbox_in))
            .await
            .map_err(|_| AskError::NoAnswer {
                within: self.within,
            })??;
        Ok(answer)
    }

    /// The answer, put together from its chunks.
    async fn answer(inbox: &mut async_nats::Subscriber) -> Result<wire::Answer, AskError> {
        let mut parts = frame::Assembler::new();
        loop {
            let message = inbox.next().await.ok_or_else(|| AskError::Connection {
                why: "the inbox ended".to_owned(),
            })?;
            if message.status == Some(StatusCode::NO_RESPONDERS) {
                return Err(AskError::DaemonAway);
            }
            let mark = message
                .headers
                .as_ref()
                .and_then(|h| h.get(frame::HEADER))
                .and_then(|v| frame::parse(v.as_str()));
            let whole = match mark {
                None => Some(message.payload.to_vec()),
                Some((index, of)) => {
                    parts
                        .add(index, of, message.payload.to_vec())
                        .map_err(|_| AskError::Garbled {
                            why: "chunks of two answers".to_owned(),
                        })?
                }
            };
            if let Some(bytes) = whole {
                return wire::Answer::decode(bytes.as_slice())
                    .map_err(|e| AskError::Garbled { why: e.to_string() });
            }
        }
    }
}

impl RunnerAsks for NatsAsks {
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
        Box::pin(async move {
            limits::check(limits::TASK, ask.task.len()).map_err(AskError::Refused)?;
            expect::child_opened(self.ask(call, Ask::OpenChild(ask)).await?)
        })
    }
    fn send_message(
        &self,
        call: String,
        ask: wire::SendMessage,
    ) -> BoxFuture<'_, Result<wire::Sent, AskError>> {
        Box::pin(async move {
            limits::check(limits::MESSAGE, ask.text.len()).map_err(AskError::Refused)?;
            expect::sent(self.ask(call, Ask::SendMessage(ask)).await?)
        })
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
    fn daemon_protocol(&self) -> BoxFuture<'_, Result<u32, AskError>> {
        Box::pin(async move {
            // A request with no ask in it: a daemon that speaks this one's protocol refuses it as empty, one that does not refuses it
            // as another version, and either answer says which version the daemon speaks.
            let bytes = wire::Request {
                protocol: spoken(),
                worker: self.worker.clone(),
                call: String::new(),
                ask: None,
            }
            .encode_to_vec();
            Ok(self.exchange(bytes).await?.protocol)
        })
    }
    fn run_ended_unrecorded(
        &self,
        call: String,
        ask: wire::RunEndedUnrecorded,
    ) -> BoxFuture<'_, Result<wire::Told, AskError>> {
        Box::pin(async move { expect::told(self.ask(call, Ask::RunEndedUnrecorded(ask)).await?) })
    }
    fn record_damaged(
        &self,
        call: String,
        ask: wire::RecordDamaged,
    ) -> BoxFuture<'_, Result<wire::Told, AskError>> {
        Box::pin(async move { expect::told(self.ask(call, Ask::RecordDamaged(ask)).await?) })
    }
    fn list_workers(&self) -> BoxFuture<'_, Result<wire::Workers, AskError>> {
        Box::pin(async move {
            expect::workers(
                self.ask(String::new(), Ask::ListWorkers(wire::ListWorkers {}))
                    .await?,
            )
        })
    }
    fn text(&self, ask: wire::Text) -> BoxFuture<'_, Result<wire::TextHeld, AskError>> {
        Box::pin(async move { expect::text_held(self.ask(String::new(), Ask::Text(ask)).await?) })
    }
}

/// A request that changes something: its worker, its call id and a digest of all its words, so that the same call with other words
/// is another request, which the daemon then answers (and may refuse for the id). [inferred] The digest is std's SipHash with its
/// fixed keys: no request is kept whole (a text is up to half a megabyte, and 4096 are remembered), and a clash needs a sender to
/// craft one against its own id only, since the worker is part of the key.
type Key = (String, String, u64);

fn digest(bytes: &[u8]) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

/// What the daemon's end made of the changes it answered: shared by those that wait for the same one.
#[derive(Default)]
struct Memory {
    made: BTreeMap<Key, Arc<OnceCell<wire::Answer>>>,
    order: VecDeque<Key>,
}

impl Memory {
    fn cell(&mut self, key: &Key) -> Arc<OnceCell<wire::Answer>> {
        if let Some(cell) = self.made.get(key) {
            return Arc::clone(cell);
        }
        if self.order.len() >= REMEMBERED {
            if let Some(old) = self.order.pop_front() {
                self.made.remove(&old);
            }
        }
        let cell = Arc::new(OnceCell::new());
        self.made.insert(key.clone(), Arc::clone(&cell));
        self.order.push_back(key.clone());
        cell
    }

    fn forget(&mut self, key: &Key) {
        self.made.remove(key);
        self.order.retain(|k| k != key);
    }
}

/// The daemon's end, serving until [`Serving::stop`].
pub struct Serving {
    task: JoinHandle<()>,
}

impl Serving {
    /// Ends the serving: what is being answered is let go.
    pub async fn stop(self) {
        self.task.abort();
        let _ = self.task.await;
    }
}

/// Subscribes to the requests and answers each with `daemon`. The subscription is made when this returns: a runner that
/// asks after it is heard.
pub async fn serve(client: Client, daemon: Arc<dyn DaemonAnswers>) -> Result<Serving, AskError> {
    let mut requests = client.subscribe(ASK_SUBJECT).await.map_err(connection)?;
    // The server has the subscription before the first request is sent: a round trip proves it.
    client.flush().await.map_err(connection)?;
    let memory = Arc::new(Mutex::new(Memory::default()));
    let task = tokio::spawn(async move {
        while let Some(message) = requests.next().await {
            tokio::spawn(answer_one(
                client.clone(),
                Arc::clone(&daemon),
                Arc::clone(&memory),
                message,
            ));
        }
    });
    Ok(Serving { task })
}

async fn answer_one(
    client: Client,
    daemon: Arc<dyn DaemonAnswers>,
    memory: Arc<Mutex<Memory>>,
    message: async_nats::Message,
) {
    let Some(reply) = message.reply.clone() else {
        return;
    };
    let answer = match wire::Request::decode(message.payload.as_ref()) {
        Err(_) => refused(&Refusal::Unknown {
            name: "garbled_request".to_owned(),
            args: BTreeMap::new(),
        }),
        Ok(request) => {
            let key = (
                request.worker.clone(),
                request.call.clone(),
                digest(message.payload.as_ref()),
            );
            // Only a request that changes something is remembered, and only an equal protocol is served at all.
            if request.call.is_empty() || !compatible(request.protocol, spoken()) {
                runner_wire::answer(daemon.as_ref(), request).await
            } else {
                let cell = memory
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .cell(&key);
                let made = cell
                    .get_or_init(|| runner_wire::answer(daemon.as_ref(), request))
                    .await
                    .clone();
                if passes(&made) {
                    memory
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .forget(&key);
                }
                made
            }
        }
    };
    send(&client, reply.as_str(), &answer).await;
}

/// An answer that a repeat may change: the daemon could not do it now.
fn passes(answer: &wire::Answer) -> bool {
    match &answer.outcome {
        Some(wire::answer::Outcome::Refusal(r)) => Refusal::from_wire(r.clone()).may_pass(),
        _ => false,
    }
}

fn refused(refusal: &Refusal) -> wire::Answer {
    wire::Answer {
        protocol: spoken(),
        outcome: Some(wire::answer::Outcome::Refusal(refusal.to_wire())),
    }
}

/// Sends the answer to the asker's inbox, in chunks when it is above the limit of one message.
async fn send(client: &Client, reply: &str, answer: &wire::Answer) {
    let bytes = answer.encode_to_vec();
    let size = frame::chunk_size(max_payload(client));
    if bytes.len() <= size {
        let _ = client.publish(reply.to_owned(), bytes.into()).await;
        return;
    }
    let chunks = frame::split(&bytes, size);
    let of = chunks.len();
    for (index, chunk) in chunks.into_iter().enumerate() {
        let mut headers = HeaderMap::new();
        headers.insert(frame::HEADER, frame::mark(index, of).as_str());
        if client
            .publish_with_headers(reply.to_owned(), headers, chunk.to_vec().into())
            .await
            .is_err()
        {
            return;
        }
    }
}

/// Says "I serve, protocol N" to every runner that is connected.
pub async fn announce(client: &Client) -> Result<(), AskError> {
    let notice = wire::Notice { protocol: spoken() };
    client
        .publish(NOTICE_SUBJECT, notice.encode_to_vec().into())
        .await
        .map_err(connection)?;
    client.flush().await.map_err(connection)
}

/// The notices of the daemon, as they come.
pub struct Hearing {
    notices: async_nats::Subscriber,
}

impl Hearing {
    /// The next notice; none when the connection is closed. A message that is no notice is not one.
    pub async fn next(&mut self) -> Option<wire::Notice> {
        loop {
            let message = self.notices.next().await?;
            if let Ok(notice) = wire::Notice::decode(message.payload.as_ref()) {
                return Some(notice);
            }
        }
    }
}

/// Listens for the daemon's notice. The subscription is the server's when this returns.
pub async fn hear(client: &Client) -> Result<Hearing, AskError> {
    let notices = client.subscribe(NOTICE_SUBJECT).await.map_err(connection)?;
    client.flush().await.map_err(connection)?;
    Ok(Hearing { notices })
}
