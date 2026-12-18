//! The runner's link to the daemon that spawned it (design 3.2, 3.3, 3.6):
//! it dials the daemon's one listener, attaches with its bootstrap token and
//! keeps the attach key it is answered in memory alone, is handed its launch
//! context, and from then on carries the daemon's orders to the machine and
//! the machine's facts and answers up: each fact a `Record` of the runner's
//! own, in the order it happened, under the key the daemon's recorder uses
//! ([`super::record_of`]).

use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use daemon_proto::ctxloom::r#type::v1::Delivery as WireDelivery;
use daemon_proto::runner::service::runner_service_client::RunnerServiceClient;
use daemon_proto::runner::{
    self as v1, attach_request, attach_response, turn_request, turn_response, AttachRequest,
    AttachResponse, Hello, TurnRequest,
};
use run_control::frontend::{Fed, Inbound, RunLink, Taken};
use run_ports::BoxFuture;
use runner_core::{Cause, Delivery, Message, Queued, Took};
use runs_application::Identity;
use tokio::sync::{mpsc, oneshot};
use tonic::service::interceptor::InterceptedService;

use super::machine::{Input, Order, Upward};
use super::up::{fed_of, hello_of, took_of};

/// The runner protocol's channel: every call it makes carries the packages
/// its owner offers in the `ctxloom-api` header, which the daemon's runner
/// service judges as it does the daemon API's ([`offering`]).
pub(crate) type Channel = InterceptedService<tonic::transport::Channel, Offering>;

/// The interceptor that puts the offer on each call of a [`Channel`].
#[derive(Clone)]
pub(crate) struct Offering(tonic::metadata::MetadataValue<tonic::metadata::Ascii>);

impl tonic::service::Interceptor for Offering {
    fn call(
        &mut self,
        mut request: tonic::Request<()>,
    ) -> Result<tonic::Request<()>, tonic::Status> {
        request
            .metadata_mut()
            .insert(daemon_proto::API_METADATA, self.0.clone());
        Ok(request)
    }
}

/// `channel` as the runner protocol's, offering `offer` on every call; none
/// when the offer is not header text.
pub(crate) fn offering(
    channel: tonic::transport::Channel,
    offer: &daemon_proto::Packages,
) -> Option<Channel> {
    let value = offer.text().parse().ok()?;
    Some(InterceptedService::new(channel, Offering(value)))
}

/// How long the daemon's listener is given to answer the dial.
pub(crate) const DIAL_TIMEOUT: Duration = Duration::from_secs(10);

/// How many messages up the control stream may wait unsent.
const CONTROL_UP: usize = 64;

/// Why the link could not be made.
#[derive(Debug)]
pub(crate) enum Unlinked {
    /// The daemon refused or broke the attach.
    Attach(tonic::Status),
    /// The control stream ended before the daemon's welcome and launch.
    NoWelcome,
    /// The daemon sent the runner away.
    Dismissed(i32),
    /// No daemon answered the dial (none serves yet, or the one that does
    /// cannot be reached): a runner that was attached tries again.
    Unreached(String),
}

/// `message` as a request presenting `bearer`.
pub(crate) fn presenting<T>(message: T, bearer: &str) -> tonic::Request<T> {
    let mut request = tonic::Request::new(message);
    if let Ok(value) = format!("Bearer {bearer}").parse() {
        request.metadata_mut().insert("authorization", value);
    }
    request
}

fn cause_of(cause: Option<v1::Cause>) -> Cause {
    let cause = cause.unwrap_or_default();
    Cause {
        stream: cause.stream,
        sequence: cause.sequence,
    }
}

fn delivery_of(delivery: i32) -> Delivery {
    match WireDelivery::try_from(delivery).unwrap_or(WireDelivery::Wake) {
        WireDelivery::Steer => Delivery::Steer,
        WireDelivery::Urgent => Delivery::Urgent,
        WireDelivery::Interrupt => Delivery::Interrupt,
        WireDelivery::Wake | WireDelivery::Unspecified => Delivery::Wake,
    }
}

/// The attached link: what the daemon said first, and its control stream.
pub(crate) struct Attached {
    /// The channel to the daemon it is attached to.
    pub channel: Channel,
    pub attach_key: String,
    pub context: v1::LaunchContext,
    pub down: tonic::Streaming<AttachResponse>,
    pub up: mpsc::Sender<AttachRequest>,
}

/// Attach the runner of `session` with its `bootstrap` bearer: the daemon's
/// welcome (its attach key) and the launch context it offers.
pub(crate) async fn attach(
    channel: Channel,
    bootstrap: &str,
    session: &str,
) -> Result<Attached, Unlinked> {
    attach_as(
        channel,
        bootstrap,
        first_hello(session),
        Awaiting::LaunchContext,
    )
    .await
}

/// Attach again the runner of `session` that holds `attach_key` (the key its first attach was
/// answered, which the daemon that is serving admits by the digest on the run's record, so a
/// daemon built after a restart admits it): attach number `attach`, saying what the runner
/// holds of the daemon's absence (`outage`). The daemon's welcome alone makes the link.
pub(crate) async fn reattach(
    channel: Channel,
    attach_key: &str,
    session: &str,
    (attach, outage): (u64, runner_core::OutageState),
) -> Result<Attached, Unlinked> {
    let mut attached = attach_as(
        channel,
        attach_key,
        hello_with_outage(session, attach, outage),
        Awaiting::Welcome,
    )
    .await?;
    // A later attach is answered no key: the one in hand is the one to keep presenting.
    if attached.attach_key.is_empty() {
        attached.attach_key = attach_key.to_string();
    }
    Ok(attached)
}

/// The hello of a runner's first attach: attach number one, which the daemon
/// keys the grant of its outage warning by, with no outage behind it.
fn first_hello(session: &str) -> Hello {
    hello_with_outage(session, 1, runner_core::OutageState::Attached)
}

/// The hello of the runner's attach number `attach`, saying what it holds of
/// the daemon's absence: the daemon records, from `Grace`, that it is back,
/// so the warned engine is told it once.
fn hello_with_outage(session: &str, attach: u64, outage: runner_core::OutageState) -> Hello {
    let outage = match outage {
        runner_core::OutageState::Attached => {
            v1::runner_state::Outage::Attached(v1::OutageAttached {})
        }
        runner_core::OutageState::Detached => {
            v1::runner_state::Outage::Detached(v1::OutageDetached {})
        }
        runner_core::OutageState::Grace => {
            v1::runner_state::Outage::Grace(v1::OutageGrace { since: None })
        }
    };
    Hello {
        session: session.to_string(),
        pid: std::process::id(),
        attach,
        state: Some(v1::RunnerState {
            outage: Some(outage),
            ..v1::RunnerState::default()
        }),
        ..Hello::default()
    }
}

/// The page of the withdrawal's record `kind` cites, when it is one.
fn withdrawn(kind: &attach_response::Kind) -> Option<Cause> {
    match kind {
        attach_response::Kind::OutageBack(back) => Some(cause_of(back.cause.clone())),
        _ => None,
    }
}

/// The page of the outage warning's grant `kind` cites, when it is one.
fn granted(kind: &attach_response::Kind) -> Option<Cause> {
    match kind {
        attach_response::Kind::OutageWarnGrant(grant) => Some(cause_of(grant.cause.clone())),
        _ => None,
    }
}

/// What an attach waits for before it is made.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Awaiting {
    /// The runner of a hosted child: the daemon's welcome, then the launch
    /// context it offers.
    LaunchContext,
    /// A terminal run's client: the welcome alone. The daemon offers a launch
    /// to the runners it spawned, and it spawned none for this run.
    Welcome,
}

/// Where an attach stands once it has heard `kind`.
#[derive(Debug, PartialEq)]
pub(crate) enum Settled {
    /// More must be heard first.
    Waiting,
    /// The link is made, with the launch context heard (none when the attach
    /// waited for none).
    Made(Option<Box<v1::LaunchContext>>),
    /// The daemon sent the runner away.
    Away(i32),
}

/// `kind` heard, `attach_key` kept (set by the welcome): what the attach has
/// come to, for an attach that `awaiting`.
pub(crate) fn settled(
    kind: Option<attach_response::Kind>,
    attach_key: &mut Option<String>,
    awaiting: Awaiting,
) -> Result<Settled, Unlinked> {
    Ok(match kind {
        Some(attach_response::Kind::Welcome(welcome)) => {
            *attach_key = Some(welcome.attach_key);
            match awaiting {
                Awaiting::Welcome => Settled::Made(None),
                Awaiting::LaunchContext => Settled::Waiting,
            }
        }
        Some(attach_response::Kind::LaunchContext(context)) => {
            attach_key.as_ref().ok_or(Unlinked::NoWelcome)?;
            Settled::Made(Some(Box::new(context)))
        }
        Some(attach_response::Kind::Dismiss(dismiss)) => Settled::Away(dismiss.why),
        _ => Settled::Waiting,
    })
}

/// Attach with `hello` as the first message up.
async fn attach_as(
    channel: Channel,
    bootstrap: &str,
    hello: Hello,
    awaiting: Awaiting,
) -> Result<Attached, Unlinked> {
    let (up, receiver) = mpsc::channel(CONTROL_UP);
    let hello = AttachRequest {
        kind: Some(attach_request::Kind::Hello(hello)),
    };
    let _ = up.send(hello).await;
    let stream = tonic::codegen::tokio_stream::wrappers::ReceiverStream::new(receiver);
    let mut down = RunnerServiceClient::new(channel.clone())
        .attach(presenting(stream, bootstrap))
        .await
        .map_err(Unlinked::Attach)?
        .into_inner();
    let mut attach_key = None;
    loop {
        let message = down
            .message()
            .await
            .map_err(Unlinked::Attach)?
            .ok_or(Unlinked::NoWelcome)?;
        match settled(message.kind, &mut attach_key, awaiting)? {
            Settled::Waiting => {}
            Settled::Away(why) => return Err(Unlinked::Dismissed(why)),
            Settled::Made(context) => {
                return Ok(Attached {
                    channel,
                    attach_key: attach_key.ok_or(Unlinked::NoWelcome)?,
                    context: context.map(|boxed| *boxed).unwrap_or_default(),
                    down,
                    up,
                })
            }
        }
    }
}

/// Carry the daemon's orders down to the machine until the control stream
/// ends; then the link is severed.
pub(crate) async fn orders(
    channel: Channel,
    attach_key: String,
    mut down: tonic::Streaming<AttachResponse>,
    machine: Sender<Input>,
) {
    while let Ok(Some(message)) = down.message().await {
        let number = message.number;
        let order = match message.kind {
            Some(attach_response::Kind::TurnReady(ready)) => {
                if let Some(turn) = ready.turn {
                    let (channel, key, machine) =
                        (channel.clone(), attach_key.clone(), machine.clone());
                    tokio::spawn(async move { feeds(channel, key, turn, machine).await });
                }
                None
            }
            Some(attach_response::Kind::Close(close)) => Some(Order::Close(cause_of(close.cause))),
            Some(attach_response::Kind::Stop(stop)) => Some(match stop.mode() {
                v1::StopMode::Interrupt => Order::Interrupt(cause_of(stop.cause)),
                v1::StopMode::Kill | v1::StopMode::Unspecified => Order::Stop(cause_of(stop.cause)),
            }),
            Some(attach_response::Kind::Clear(clear)) => Some(Order::Clear {
                clear_id: clear.clear_id,
                cause: cause_of(clear.cause),
            }),
            // Sent away: nothing recorded asks it, so it cites no page.
            Some(attach_response::Kind::Dismiss(_)) => Some(Order::Stop(cause_of(None))),
            Some(kind) => {
                let input = granted(&kind)
                    .map(Input::WarnGranted)
                    .or_else(|| withdrawn(&kind).map(Input::WarnWithdrawn));
                if let Some(input) = input {
                    if machine.send(input).is_err() {
                        return;
                    }
                }
                None
            }
            None => None,
        };
        if let Some(order) = order {
            if machine.send(Input::Control { number, order }).is_err() {
                return;
            }
        }
    }
    let _ = machine.send(Input::Severed);
}

/// What the runner is attached with now: the channel to the daemon serving, the key it presents
/// and the way up its control stream. Replaced at each attach, so what the machine says up goes
/// to the daemon that is there when it is said.
pub(crate) struct Current(Mutex<(Channel, String, mpsc::Sender<AttachRequest>)>);

impl Current {
    pub(crate) fn new(
        channel: Channel,
        attach_key: String,
        up: mpsc::Sender<AttachRequest>,
    ) -> Current {
        Current(Mutex::new((channel, attach_key, up)))
    }

    pub(crate) fn set(
        &self,
        channel: Channel,
        attach_key: String,
        up: mpsc::Sender<AttachRequest>,
    ) {
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = (channel, attach_key, up);
    }

    fn channel_and_key(&self) -> (Channel, String) {
        let held = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (held.0.clone(), held.1.clone())
    }

    fn up(&self) -> mpsc::Sender<AttachRequest> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .2
            .clone()
    }
}

/// Carry what the runner answers up its control stream to whichever daemon it is attached to
/// now. An answer made while no daemon is attached is for a stream that is gone: it is dropped,
/// the daemon that comes back asks again of what it still owes.
pub(crate) async fn forward(mut answers: mpsc::Receiver<AttachRequest>, current: Arc<Current>) {
    while let Some(answer) = answers.recv().await {
        let _ = current.up().send(answer).await;
    }
}

/// Keep the runner attached to the daemon that serves, for as long as its machine takes input
/// (the daemon's death is the runner's outage, never its end). `first` is served ([`orders`],
/// which tells the machine when the stream breaks); then the runner redials on `backoff`, `dial`
/// being one try at it (attach number as given), and each time it is attached again it tells
/// the machine (`Input::Restored`), so what it held is sent, and serves that attach in turn. A
/// daemon that sends it away (its run ended while no daemon served) ends the runner: its engine
/// is stopped. Nothing here sleeps but the backoff's wait, and nothing probes the daemon.
pub(crate) async fn keep_attached<A, Dial, DialFut, Serve, ServeFut>(
    first: A,
    mut dial: Dial,
    mut serve: Serve,
    mut backoff: daemon_api_client::Backoff,
    machine: Sender<Input>,
) where
    Dial: FnMut(u64) -> DialFut,
    DialFut: std::future::Future<Output = Result<A, Unlinked>>,
    Serve: FnMut(A) -> ServeFut,
    ServeFut: std::future::Future<Output = ()>,
{
    let mut attach = 1;
    serve(first).await;
    loop {
        let attached = loop {
            tokio::time::sleep(backoff.next_delay()).await;
            attach += 1;
            match dial(attach).await {
                Ok(attached) => break attached,
                Err(Unlinked::Dismissed(_)) => {
                    // Its run ended while no daemon served: the engine is stopped, and the
                    // runner ends with it.
                    let order = Order::Stop(cause_of(None));
                    let _ = machine.send(Input::Control { number: 0, order });
                    return;
                }
                Err(_) => {}
            }
        };
        backoff.restart();
        if machine.send(Input::Restored).is_err() {
            return;
        }
        serve(attached).await;
    }
}

/// One turn's Turn stream: each message fed to the machine, answered up the
/// stream with how the engine took it.
async fn feeds(channel: Channel, attach_key: String, turn: v1::TurnRef, machine: Sender<Input>) {
    let (up, receiver) = mpsc::channel(CONTROL_UP);
    let open = TurnRequest {
        kind: Some(turn_request::Kind::Open(v1::Open { turn: Some(turn) })),
    };
    let _ = up.send(open).await;
    let stream = tonic::codegen::tokio_stream::wrappers::ReceiverStream::new(receiver);
    let Ok(response) = RunnerServiceClient::new(channel)
        .turn(presenting(stream, &attach_key))
        .await
    else {
        return;
    };
    let mut down = response.into_inner();
    while let Ok(Some(message)) = down.message().await {
        let Some(turn_response::Kind::Feed(feed)) = message.kind else {
            continue;
        };
        let (answer, answered) = oneshot::channel();
        let input = Input::Feed {
            cause: cause_of(feed.cause),
            message: Message {
                id: feed.message_id.clone(),
                text: feed.text,
                delivery: delivery_of(feed.delivery),
            },
            answer,
        };
        if machine.send(input).is_err() {
            return;
        }
        let took = answered.await.unwrap_or(Took::NoEngine);
        let _ = up.send(answer_of(feed.message_id, took)).await;
    }
}

/// How the engine took message `id`, as the Turn stream answers it.
fn answer_of(id: String, took: Took) -> TurnRequest {
    let queued = |queued: Queued| match queued {
        Queued::Written => v1::Queued::Written,
        Queued::Held => v1::Queued::Held,
        Queued::Interrupting => v1::Queued::Interrupting,
        Queued::Already => v1::Queued::Already,
    };
    let kind = match took {
        Took::Queued(taken) => turn_request::Kind::Took(v1::Took {
            message_id: id,
            queued: queued(taken).into(),
        }),
        Took::NoEngine => {
            let error = runner_core::RunnerError::NoEngine {
                message: id.clone(),
            };
            turn_request::Kind::Refused(v1::Refused {
                message_id: id,
                why: coded_diagnostic::Diagnostic::code(&error).to_string(),
            })
        }
        Took::Refused { why } => turn_request::Kind::Refused(v1::Refused {
            message_id: id,
            why,
        }),
    };
    TurnRequest { kind: Some(kind) }
}

/// Send what the machine says up, in order, until it says the engine has
/// ended ([`super::upward::carry`]): each fact recorded by `Record`, each
/// answer to an order up the control stream. What is said in the runner's log.
/// Each fact is recorded to the daemon `current` names when it is sent, so one held
/// while no daemon served is recorded to the next that does, under the key it was
/// recorded by.
pub(crate) async fn upward(
    current: Arc<Current>,
    who: Identity,
    transcripts: Option<String>,
    control: mpsc::Sender<AttachRequest>,
    from_machine: mpsc::UnboundedReceiver<Upward>,
    say: impl Fn(String),
) {
    let record = |request: v1::RecordRequest| {
        let (channel, attach_key) = current.channel_and_key();
        let mut client = RunnerServiceClient::new(channel);
        let request = presenting(request, &attach_key);
        async move {
            client
                .record(request)
                .await
                .map(tonic::Response::into_inner)
        }
    };
    super::upward::carry(
        record,
        daemon_api_client::Backoff::for_deadline(daemon_api_client::CHILD_DEFAULT_WAIT),
        (&who, transcripts.as_deref()),
        control,
        from_machine,
        say,
    )
    .await;
}

/// The terminal run client's end of its run's link: the daemon's feeds
/// (each Turn stream a `TurnReady` opens) and its stop orders, as one
/// stream of [`Inbound`], and each feed's answer routed up the Turn stream
/// it came down.
pub(crate) struct GrpcRunLink {
    /// The bearer to present on the next attach: the attach key this one was
    /// answered (the first attach is made with the run's bootstrap bearer,
    /// which is spent), else the one it was made with.
    attach_key: String,
    inbound: mpsc::Receiver<Inbound>,
    /// The Turn stream each unanswered feed (by sequence) came down.
    routes: Arc<Mutex<HashMap<u64, mpsc::Sender<TurnRequest>>>>,
}

impl GrpcRunLink {
    /// The bearer a later attach of this run presents.
    pub(crate) fn attach_key(&self) -> &str {
        &self.attach_key
    }
}

impl RunLink for GrpcRunLink {
    fn next(&mut self) -> BoxFuture<'_, Option<Inbound>> {
        Box::pin(self.inbound.recv())
    }

    fn took<'a>(&'a self, fed: &'a Fed, taken: Taken) -> BoxFuture<'a, ()> {
        let route = self
            .routes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&fed.sequence);
        Box::pin(async move {
            if let Some(up) = route {
                let _ = up.send(took_of(&fed.message_id, &taken)).await;
            }
        })
    }
}

/// Attach the run client of `session` with the run's `credential`, resuming
/// after `resume_after`: its link, fed from the control stream's stop orders
/// and from each Turn stream the daemon opens for it.
pub(crate) async fn attach_run(
    channel: Channel,
    credential: &str,
    session: &str,
    resume_after: u64,
) -> Result<GrpcRunLink, Unlinked> {
    let attached = attach_as(
        channel.clone(),
        credential,
        hello_of(session, resume_after),
        Awaiting::Welcome,
    )
    .await?;
    // A first attach is answered the attach key; a later one, made with it,
    // is answered none: the key in hand is the one to keep presenting.
    let attach_key = match attached.attach_key.is_empty() {
        true => credential.to_string(),
        false => attached.attach_key,
    };
    let (to_client, inbound) = mpsc::channel(CONTROL_UP);
    let routes = Arc::default();
    tokio::spawn(run_orders(
        channel,
        attach_key.clone(),
        (attached.down, attached.up),
        to_client,
        Arc::clone(&routes),
    ));
    Ok(GrpcRunLink {
        attach_key,
        inbound,
        routes,
    })
}

/// The control stream of a run client: each `TurnReady` is queued to be fed in the order the
/// daemon told it ([`feed_in_order`]); a close, a stop or a dismissal is a [`Inbound::Stop`]. The
/// stream's end drops the sender, which the client reads as a lost link.
async fn run_orders(
    channel: Channel,
    attach_key: String,
    (mut down, up): (
        tonic::Streaming<AttachResponse>,
        mpsc::Sender<AttachRequest>,
    ),
    to_client: mpsc::Sender<Inbound>,
    routes: Arc<Mutex<HashMap<u64, mpsc::Sender<TurnRequest>>>>,
) {
    // The control stream's way up stays open as long as its way down: the daemon
    // ends a run's attachment when the client's side of it closes, and a client
    // that dropped it here was dismissed the moment it attached.
    let _held_open = up;
    let (ready, turns) = mpsc::channel(CONTROL_UP);
    let stop_to = to_client.clone();
    tokio::spawn(feed_in_order(turns, move |turn| {
        run_feeds(
            channel.clone(),
            attach_key.clone(),
            turn,
            to_client.clone(),
            Arc::clone(&routes),
        )
    }));
    while let Ok(Some(message)) = down.message().await {
        match message.kind {
            Some(attach_response::Kind::TurnReady(ready_turn)) => {
                if let Some(turn) = ready_turn.turn {
                    let _ = ready.send(turn).await;
                }
            }
            Some(
                attach_response::Kind::Close(_)
                | attach_response::Kind::Stop(_)
                | attach_response::Kind::Dismiss(_),
            ) => {
                let _ = stop_to.send(Inbound::Stop).await;
                return;
            }
            _ => {}
        }
    }
}

/// Feed each turn of `ready`, which the daemon told in sequence order, through `feed`, one at a
/// time: a turn's Turn stream is open until the client has answered each of its messages, so the
/// next turn's is opened after that, and what the daemon lists as owed at an attach is posted in
/// the order it listed it. Each turn's own at-most-once gate (the daemon records it fed before it
/// sends it) is the daemon's and is untouched.
async fn feed_in_order<F, Fut>(mut ready: mpsc::Receiver<v1::TurnRef>, mut feed: F)
where
    F: FnMut(v1::TurnRef) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    while let Some(turn) = ready.recv().await {
        feed(turn).await;
    }
}

/// One Turn stream: each feed forwarded to the client, its route kept for the
/// answer.
async fn run_feeds(
    channel: Channel,
    attach_key: String,
    turn: v1::TurnRef,
    to_client: mpsc::Sender<Inbound>,
    routes: Arc<Mutex<HashMap<u64, mpsc::Sender<TurnRequest>>>>,
) {
    let (up, receiver) = mpsc::channel(CONTROL_UP);
    let open = TurnRequest {
        kind: Some(turn_request::Kind::Open(v1::Open { turn: Some(turn) })),
    };
    let _ = up.send(open).await;
    let stream = tonic::codegen::tokio_stream::wrappers::ReceiverStream::new(receiver);
    let Ok(response) = RunnerServiceClient::new(channel)
        .turn(presenting(stream, &attach_key))
        .await
    else {
        return;
    };
    let mut down = response.into_inner();
    while let Ok(Some(message)) = down.message().await {
        let Some(turn_response::Kind::Feed(feed)) = message.kind else {
            continue;
        };
        let fed = fed_of(&feed);
        routes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(fed.sequence, up.clone());
        if to_client.send(Inbound::Feed(fed)).await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
#[path = "link.test.rs"]
mod tests;
