//! The runner service's `Attach` and the registry of attached runners:
//! driven over a real listener, as a runner dials it.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use angzarr_embedded::v1::Uuid;
use daemon_api::{Due, MessageTexts, Pending, RunOwed};
use daemon_proto::ctxloom::r#type::v1::Delivery;
use daemon_proto::runner::service::runner_service_client::RunnerServiceClient;
use daemon_proto::runner::service::runner_service_server::RunnerServiceServer;
use daemon_proto::runner::{
    attach_request, attach_response, Alive, Applied, AttachRequest, AttachResponse, DismissReason,
    Flushed, Hello, Leaving,
};
use run_ports::{Bearer, Token, TokenSource};
use runs_application::{
    ChildEvidence, ChildPlans, Identity, MemoryRunRecords, RunFacts, RunGate, RunRecord, RunRecords,
};
use tokio::sync::mpsc;
use tonic::codegen::tokio_stream::wrappers::ReceiverStream;
use tonic::transport::{Channel, Server};
use tonic::{Code, Request};

use crate::runner::{ControlEvents, Registry, RunnerServer, Unsent};

pub(crate) const RUN: &str = "5f0c7a52-1111-5111-8111-000000000001";
pub(crate) const SESSION: &str = "5f0c7a52-2222-5222-8222-000000000002";

fn uuid_of(text: &str) -> Uuid {
    Uuid::from_bytes(*uuid::Uuid::parse_str(text).unwrap().as_bytes())
}

fn key() -> Token {
    Token::from_bytes([77; 32])
}

pub(crate) fn bootstrap() -> Token {
    Token::from_bytes([42; 32])
}

struct NoPlans;

impl ChildPlans for NoPlans {
    fn plan(&self, _: &RunFacts, _: &sessions::LaunchChild) -> Option<ChildEvidence> {
        None
    }

    fn owner_place(&self, _: &RunFacts) -> Option<runs_application::OwnerPlace> {
        None
    }
}

/// Mints the attach key the tests know.
struct Mints;

impl TokenSource for Mints {
    fn mint(&self) -> Token {
        key()
    }
}

/// A run whose attach key is issued.
pub(crate) fn store() -> Arc<MemoryRunRecords> {
    launched(Some(key().digest()))
}

/// A run launched with its bootstrap token and nothing exchanged.
fn unexchanged() -> Arc<MemoryRunRecords> {
    launched(None)
}

fn launched(attach: Option<run_ports::TokenDigest>) -> Arc<MemoryRunRecords> {
    let store = Arc::new(MemoryRunRecords::default());
    let identity = Identity {
        run: uuid_of(RUN),
        session: uuid_of(SESSION),
        incarnation: 1,
        harp: "owl".to_string(),
        depth: 0,
    };
    store.launched(
        RUN,
        RunRecord {
            facts: RunFacts {
                identity,
                project_id: "calm-otter".to_string(),
            },
            delegation_limit: 3,
            fact_urls: Vec::new(),
            bootstrap: bootstrap().digest(),
            attach,
            footprint: None,
        },
    );
    store
}

/// What the control stream told the daemon.
#[derive(Default)]
struct Heard {
    seen: Mutex<Vec<String>>,
    wake: tokio::sync::Notify,
    /// The streams held and let go, apart from what the stream says.
    holds: Mutex<Vec<String>>,
    held: tokio::sync::Notify,
}

impl Heard {
    fn note(&self, what: String) {
        self.seen.lock().unwrap().push(what);
        self.wake.notify_one();
    }

    fn hold(&self, what: String) {
        self.holds.lock().unwrap().push(what);
        self.held.notify_one();
    }

    /// Wait until `count` holds and releases were noted, and what they were.
    async fn held_until(&self, count: usize) -> Vec<String> {
        // Bounded only so a stream that never says it was held fails the test
        // instead of hanging it.
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            loop {
                let holds = self.holds.lock().unwrap().clone();
                if holds.len() >= count {
                    return holds;
                }
                self.held.notified().await;
            }
        })
        .await
        .expect("the stream was held and let go as the test expects")
    }

    /// Wait until `count` messages were heard, and what they were.
    async fn until(&self, count: usize) -> Vec<String> {
        loop {
            let seen = self.seen.lock().unwrap().clone();
            if seen.len() >= count {
                return seen;
            }
            self.wake.notified().await;
        }
    }
}

impl ControlEvents for Heard {
    fn alive(&self, run: &str) {
        self.note(format!("alive {run}"));
    }

    fn applied(&self, run: &str, applied: &Applied) {
        self.note(format!("applied {run} {}", applied.number));
    }

    fn flushed(&self, run: &str) {
        self.note(format!("flushed {run}"));
    }

    fn holding(self: Arc<Self>, run: &str) -> Option<Box<dyn std::any::Any + Send>> {
        self.hold(format!("holding {run}"));
        Some(Box::new(Released {
            heard: Arc::clone(&self),
            run: run.to_string(),
        }))
    }
}

/// What a runner's open stream holds: noted when it is let go.
struct Released {
    heard: Arc<Heard>,
    run: String,
}

impl Drop for Released {
    fn drop(&mut self) {
        self.heard.hold(format!("released {}", self.run));
    }
}

/// Writes nothing: the control stream's tests make none.
pub(crate) struct Unwritten;

impl crate::RunnerWrites for Unwritten {
    fn record<'a>(
        &'a self,
        _: &'a angzarr_coordinator::Credential,
        _: Option<&'a str>,
        _: daemon_proto::runner::RecordRequest,
    ) -> angzarr_coordinator::angzarr_ports::BoxFuture<
        'a,
        Result<daemon_proto::runner::RecordResponse, tonic::Status>,
    > {
        Box::pin(async { Err(tonic::Status::unimplemented("unwritten")) })
    }

    fn send<'a>(
        &'a self,
        _: &'a angzarr_coordinator::Credential,
        _: Option<&'a str>,
        _: daemon_proto::runner::SendRequest,
    ) -> angzarr_coordinator::angzarr_ports::BoxFuture<
        'a,
        Result<daemon_proto::runner::SendResponse, tonic::Status>,
    > {
        Box::pin(async { Err(tonic::Status::unimplemented("unwritten")) })
    }
}

/// A daemon over `store`: its gate and its registry are its own, and nothing
/// else of it survives a stop.
pub(crate) struct Daemon {
    pub(crate) registry: Arc<Registry>,
    heard: Arc<Heard>,
    pub(crate) channel: Channel,
}

pub(crate) async fn daemon_over(store: &Arc<MemoryRunRecords>) -> Daemon {
    daemon_serving(store, Arc::new(Unwritten), None).await
}

/// What a daemon serving a terminal run from the run feed is given.
pub(crate) type FeedPorts = (
    Arc<dyn daemon_api::RunOwed>,
    Arc<dyn daemon_api::MessageTexts>,
);

/// A daemon over `store` writing through `writes`, serving the run feed when
/// it is given one.
pub(crate) async fn daemon_serving(
    store: &Arc<MemoryRunRecords>,
    writes: Arc<dyn crate::RunnerWrites>,
    feed: Option<FeedPorts>,
) -> Daemon {
    let gate = RunGate::new(
        Arc::clone(store) as Arc<dyn RunRecords>,
        Arc::new(NoPlans),
        Arc::new(Mints),
    );
    let registry = Arc::new(Registry::default());
    let heard = Arc::new(Heard::default());
    let server = RunnerServer::new(
        Arc::new(gate),
        Arc::clone(&registry),
        Arc::clone(&heard) as Arc<dyn ControlEvents>,
        writes,
    );
    let server = match feed {
        Some((owed, texts)) => server.with_feed(owed, texts),
        None => server,
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(
        Server::builder()
            .add_service(RunnerServiceServer::new(server))
            .serve_with_incoming(tokio_stream::wrappers::TcpListenerStream::new(listener)),
    );
    let channel = Channel::from_shared(format!("http://{addr}"))
        .unwrap()
        .connect()
        .await
        .unwrap();
    Daemon {
        registry,
        heard,
        channel,
    }
}

/// The run feed, as a test moves it: what each run owes, and a position
/// that moves with every change.
#[derive(Default)]
pub(crate) struct Owes {
    pub(crate) state: Mutex<(u64, BTreeMap<String, Vec<Due>>)>,
    moved: tokio::sync::Notify,
}

impl Owes {
    pub(crate) fn set(&self, run: &str, dues: Vec<Due>) {
        let mut state = self.state.lock().unwrap();
        state.0 += 1;
        state.1.insert(run.to_string(), dues);
        drop(state);
        self.moved.notify_waiters();
    }
}

impl RunOwed for Owes {
    fn owed<'a>(&'a self, run: &'a str, after: u64) -> Pending<'a, Option<Vec<Due>>> {
        Box::pin(async move {
            let state = self.state.lock().unwrap();
            state.1.get(run).map(|dues| {
                dues.iter()
                    .filter(|due| after == 0 || due.sequence() > after)
                    .cloned()
                    .collect()
            })
        })
    }

    fn position(&self) -> u64 {
        self.state.lock().unwrap().0
    }

    fn changed(&self, since: u64) -> Pending<'_, u64> {
        Box::pin(async move {
            loop {
                let moved = self.moved.notified();
                tokio::pin!(moved);
                moved.as_mut().enable();
                let position = self.position();
                if position > since {
                    return position;
                }
                moved.await;
            }
        })
    }
}

pub(crate) struct Texts;

impl MessageTexts for Texts {
    fn text<'a>(
        &'a self,
        _: &'a str,
        message_id: &'a str,
        retry: bool,
    ) -> Pending<'a, Option<String>> {
        Box::pin(async move {
            (message_id != "unknown").then(|| match retry {
                true => format!("text of {message_id} (a retry)"),
                false => format!("text of {message_id}"),
            })
        })
    }
}

pub(crate) fn turn_due(sequence: u64, ids: &[&str]) -> Due {
    Due::Turn {
        sequence,
        session: SESSION.to_string(),
        message_ids: ids.iter().map(|id| id.to_string()).collect(),
        delivery: Delivery::Wake.into(),
        attempts: 0,
        retry: false,
    }
}

pub(crate) fn hello(session: &str) -> AttachRequest {
    hello_after(session, 0)
}

/// A Hello of a client that handled the run stream up to `resume_after`.
pub(crate) fn hello_after(session: &str, resume_after: u64) -> AttachRequest {
    AttachRequest {
        kind: Some(attach_request::Kind::Hello(Hello {
            runner_id: "runner-1".to_string(),
            session: session.to_string(),
            resume_after,
            ..Hello::default()
        })),
    }
}

pub(crate) fn with_key<T>(message: T, bearer: &Bearer) -> Request<T> {
    let mut request = Request::new(message);
    request.metadata_mut().insert(
        "authorization",
        format!("Bearer {}", bearer.expose()).parse().unwrap(),
    );
    request
}

/// A runner's side of one control stream: what it sends, and what comes down.
pub(crate) struct Stream {
    pub(crate) up: mpsc::Sender<AttachRequest>,
    pub(crate) down: tonic::Streaming<AttachResponse>,
}

pub(crate) async fn dial(
    channel: &Channel,
    bearer: &Bearer,
    first: AttachRequest,
) -> Result<Stream, tonic::Status> {
    let (up, receiver) = mpsc::channel(8);
    up.send(first).await.unwrap();
    let down = RunnerServiceClient::new(channel.clone())
        .attach(with_key(ReceiverStream::new(receiver), bearer))
        .await?
        .into_inner();
    Ok(Stream { up, down })
}

pub(crate) fn attach_key() -> Bearer {
    Bearer::compose(RUN, &key())
}

/// A runner presenting its attach key and a Hello for its own session is welcomed as message 1 and
/// registered as attached.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_runner_with_its_attach_key_is_welcomed_and_registered() {
    let daemon = daemon_over(&store()).await;
    let mut runner = dial(&daemon.channel, &attach_key(), hello(SESSION))
        .await
        .unwrap();
    let welcome = runner.down.message().await.unwrap().unwrap();
    assert_eq!(welcome.number, 1);
    assert!(matches!(
        welcome.kind,
        Some(attach_response::Kind::Welcome(ref w)) if w.resume_after == 0
    ));
    assert!(daemon.registry.is_attached(RUN));
}

/// Another run's key and the user's bearer are UNAUTHENTICATED on Attach, and no runner is
/// registered.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn what_is_not_an_attach_key_is_unauthenticated() {
    let daemon = daemon_over(&store()).await;
    let cases = [
        (
            "another key",
            Bearer::compose(RUN, &Token::from_bytes([1; 32])),
        ),
        ("the user bearer", Bearer::user(&key())),
    ];
    for (what, bearer) in cases {
        let refused = dial(&daemon.channel, &bearer, hello(SESSION)).await.err();
        assert_eq!(
            refused.map(|s| s.code()),
            Some(Code::Unauthenticated),
            "{what}"
        );
    }
    assert!(!daemon.registry.is_attached(RUN));
}

/// The first attach is made with the bootstrap token and answered with the attach key; the key is
/// what the runner presents from then on, and the bootstrap token is void and is answered no second
/// key.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_bootstrap_token_is_exchanged_once_for_the_attach_key() {
    let store = unexchanged();
    let daemon = daemon_over(&store).await;
    let boot = Bearer::compose(RUN, &bootstrap());
    let mut runner = dial(&daemon.channel, &boot, hello(SESSION)).await.unwrap();
    let welcome = runner.down.message().await.unwrap().unwrap();
    let Some(attach_response::Kind::Welcome(welcome)) = welcome.kind else {
        panic!("a welcome")
    };
    assert_eq!(welcome.attach_key, attach_key().expose());
    assert!(daemon.registry.is_attached(RUN));
    assert_eq!(store.get(RUN).unwrap().attach, Some(key().digest()));
    // Presented again, the bootstrap token is refused; the key is welcomed
    // and is answered no second key.
    let again = dial(&daemon.channel, &boot, hello(SESSION)).await.err();
    assert_eq!(again.map(|s| s.code()), Some(Code::Unauthenticated));
    let mut redial = dial(&daemon.channel, &attach_key(), hello(SESSION))
        .await
        .unwrap();
    let welcome = redial.down.message().await.unwrap().unwrap();
    assert!(matches!(
        welcome.kind,
        Some(attach_response::Kind::Welcome(ref w)) if w.attach_key.is_empty()
    ));
}

/// The exchange is spent only by a stream that went on to be served: a stream that never says
/// Hello, or says it for another session, leaves the bootstrap token good.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_bootstrap_attach_that_fails_before_the_exchange_spends_nothing() {
    let store = unexchanged();
    let daemon = daemon_over(&store).await;
    let boot = Bearer::compose(RUN, &bootstrap());
    let alive = AttachRequest {
        kind: Some(attach_request::Kind::Alive(Alive {})),
    };
    assert!(dial(&daemon.channel, &boot, alive).await.is_err());
    let mut wrong = dial(&daemon.channel, &boot, hello("not-its-session"))
        .await
        .unwrap();
    assert!(matches!(
        wrong.down.message().await.unwrap().unwrap().kind,
        Some(attach_response::Kind::Dismiss(_))
    ));
    assert_eq!(store.get(RUN).unwrap().attach, None);
    assert!(dial(&daemon.channel, &boot, hello(SESSION)).await.is_ok());
}

/// An Attach stream whose first message is not Hello is refused as an invalid argument under its
/// own hello-missing code, and registers nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_stream_that_does_not_begin_with_hello_is_refused_by_code() {
    let daemon = daemon_over(&store()).await;
    let alive = AttachRequest {
        kind: Some(attach_request::Kind::Alive(Alive {})),
    };
    let refused = dial(&daemon.channel, &attach_key(), alive)
        .await
        .err()
        .unwrap();
    assert_eq!(refused.code(), Code::InvalidArgument);
    assert_eq!(refused.message(), "daemon-api-runner-hello-missing");
    assert!(!daemon.registry.is_attached(RUN));
}

/// A Hello naming a session other than the run's is dismissed as an unknown session, the stream
/// ends and the runner is not registered.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_hello_for_another_session_is_dismissed_unknown_and_not_registered() {
    let daemon = daemon_over(&store()).await;
    let mut runner = dial(&daemon.channel, &attach_key(), hello("not-its-session"))
        .await
        .unwrap();
    let answer = runner.down.message().await.unwrap().unwrap();
    assert!(matches!(
        answer.kind,
        Some(attach_response::Kind::Dismiss(ref d)) if d.why() == DismissReason::UnknownSession
    ));
    assert!(runner.down.message().await.unwrap().is_none());
    assert!(!daemon.registry.is_attached(RUN));
}

/// The daemon's messages to an attached runner are numbered in sequence, after the Welcome which is
/// number 1.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_daemon_sends_to_an_attached_runner_numbered_from_one() {
    let daemon = daemon_over(&store()).await;
    let mut runner = dial(&daemon.channel, &attach_key(), hello(SESSION))
        .await
        .unwrap();
    runner.down.message().await.unwrap().unwrap(); // Welcome, number 1
    let leaving = || attach_response::Kind::Leaving(Leaving { back_within: None });
    assert_eq!(daemon.registry.send(RUN, leaving()), Ok(2));
    assert_eq!(daemon.registry.send(RUN, leaving()), Ok(3));
    let first = runner.down.message().await.unwrap().unwrap();
    let second = runner.down.message().await.unwrap().unwrap();
    assert_eq!((first.number, second.number), (2, 3));
}

/// A runner's Alive, Applied and Flushed messages reach the daemon's control events keyed by their
/// run, in order.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn the_control_messages_up_reach_the_daemon_by_run() {
    let daemon = daemon_over(&store()).await;
    let runner = dial(&daemon.channel, &attach_key(), hello(SESSION))
        .await
        .unwrap();
    for kind in [
        attach_request::Kind::Alive(Alive {}),
        attach_request::Kind::Applied(Applied {
            number: 2,
            ..Applied::default()
        }),
        attach_request::Kind::Flushed(Flushed {}),
    ] {
        runner
            .up
            .send(AttachRequest { kind: Some(kind) })
            .await
            .unwrap();
    }
    assert_eq!(
        daemon.heard.until(3).await,
        [
            format!("alive {RUN}"),
            format!("applied {RUN} 2"),
            format!("flushed {RUN}")
        ]
    );
}

/// The daemon can be replaced while the runner lives: a daemon built over the same run records
/// admits the key the first admitted and the runner becomes its attached runner.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_replacement_daemon_over_the_same_records_admits_the_runners_redial() {
    let store = store();
    let first = daemon_over(&store).await;
    let before = dial(&first.channel, &attach_key(), hello(SESSION))
        .await
        .unwrap();
    drop(before);
    let second = daemon_over(&store).await;
    let mut runner = dial(&second.channel, &attach_key(), hello(SESSION))
        .await
        .unwrap();
    let welcome = runner.down.message().await.unwrap().unwrap();
    assert!(matches!(
        welcome.kind,
        Some(attach_response::Kind::Welcome(_))
    ));
    assert!(second.registry.is_attached(RUN));
}

/// Sending to a run with no runner attached is refused as not attached, under its stable code.
#[test]
fn sending_to_a_run_nothing_is_attached_for_is_refused_by_code() {
    let registry = Registry::default();
    let refused = registry
        .send(
            RUN,
            attach_response::Kind::Leaving(Leaving { back_within: None }),
        )
        .unwrap_err();
    assert!(matches!(refused, Unsent::NotAttached(_)));
    assert_eq!(
        coded_diagnostic::Diagnostic::code(&refused),
        "daemon-api-runner-not-attached"
    );
}

/// A later attach of a run replaces the earlier one: messages go to the later stream, and the
/// earlier attachment ending does not detach the later runner.
#[test]
fn a_later_attach_of_a_run_takes_the_earlier_ones_place() {
    let registry = Arc::new(Registry::default());
    let (first, mut first_down) = registry.attach(RUN);
    let (second, mut second_down) = registry.attach(RUN);
    let kind = || attach_response::Kind::Leaving(Leaving { back_within: None });
    assert_eq!(registry.send(RUN, kind()), Ok(1));
    // The earlier stream ended with its sender's replacement; the later holds.
    assert!(first_down.try_recv().is_err());
    assert_eq!(second_down.try_recv().map(|m| m.number), Ok(1));
    // The earlier attachment ending does not detach the later runner.
    drop(first);
    assert!(registry.is_attached(RUN));
    drop(second);
    assert!(!registry.is_attached(RUN));
}

/// The daemon never waits on a runner that does not read: past the control backlog a send is
/// refused as backlogged.
#[test]
fn a_runner_that_does_not_read_is_refused_not_waited_for() {
    let registry = Arc::new(Registry::default());
    let (_attachment, _down) = registry.attach(RUN);
    let kind = || attach_response::Kind::Leaving(Leaving { back_within: None });
    for number in 1..=crate::runner::CONTROL_BACKLOG as u64 {
        assert_eq!(registry.send(RUN, kind()), Ok(number));
    }
    let refused = registry.send(RUN, kind()).unwrap_err();
    assert!(matches!(refused, Unsent::Backlogged(_)));
    assert_eq!(
        coded_diagnostic::Diagnostic::code(&refused),
        "daemon-api-runner-backlogged"
    );
}

/// A refusal to send is its inner diagnostic, whole: its code, its args and its rendering name the
/// run.
#[test]
fn a_refusal_to_send_carries_the_run_it_names() {
    let registry = Registry::default();
    let refused = registry
        .send(
            RUN,
            attach_response::Kind::Leaving(Leaving { back_within: None }),
        )
        .unwrap_err();
    let args = coded_diagnostic::Diagnostic::args(&refused);
    assert_eq!(args.len(), 1);
    assert_eq!(args[0].0, "run");
    assert_eq!(
        refused.to_string(),
        format!("daemon-api-runner-not-attached run={RUN}")
    );
}

/// The context offered for the run's first incarnation.
fn offered() -> daemon_proto::runner::LaunchContext {
    daemon_proto::runner::LaunchContext {
        incarnation: "1".to_string(),
        run_root: RUN.to_string(),
        face: daemon_proto::runner::Face::Driven.into(),
        ..Default::default()
    }
}

/// The daemon says `Leaving` to the attached runner: a marker the tests read
/// up to, so a message the attach did not send is seen as its absence, never
/// waited for.
fn mark(daemon: &Daemon) {
    daemon
        .registry
        .send(RUN, attach_response::Kind::Leaving(Leaving::default()))
        .unwrap();
}

/// A hello from a runner that holds `incarnation`'s context.
fn hello_holding(incarnation: &str) -> AttachRequest {
    AttachRequest {
        kind: Some(attach_request::Kind::Hello(Hello {
            runner_id: "runner-1".to_string(),
            session: SESSION.to_string(),
            state: Some(daemon_proto::runner::RunnerState {
                incarnation: incarnation.to_string(),
                ..Default::default()
            }),
            ..Hello::default()
        })),
    }
}

/// A runner that holds no launch context is sent the one offered for its run, right after its
/// welcome.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_runner_holding_no_context_is_sent_the_offered_one_after_its_welcome() {
    let daemon = daemon_over(&store()).await;
    daemon.registry.offer(RUN, offered());
    let mut runner = dial(&daemon.channel, &attach_key(), hello(SESSION))
        .await
        .unwrap();
    let welcome = runner.down.message().await.unwrap().unwrap();
    assert!(matches!(
        welcome.kind,
        Some(attach_response::Kind::Welcome(_))
    ));
    // A marker after the attach: what the attach sent comes before it.
    mark(&daemon);
    let next = runner.down.message().await.unwrap().unwrap();
    assert_eq!(next.number, 2);
    assert_eq!(
        next.kind,
        Some(attach_response::Kind::LaunchContext(offered()))
    );
}

/// A runner whose hello says it holds the offered incarnation's context is not sent it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_runner_holding_the_offered_incarnation_is_not_sent_it_again() {
    let daemon = daemon_over(&store()).await;
    daemon.registry.offer(RUN, offered());
    let mut runner = dial(&daemon.channel, &attach_key(), hello_holding("1"))
        .await
        .unwrap();
    let _welcome = runner.down.message().await.unwrap().unwrap();
    mark(&daemon);
    let next = runner.down.message().await.unwrap().unwrap();
    assert!(matches!(next.kind, Some(attach_response::Kind::Leaving(_))));
}

/// A runner that holds an earlier incarnation's context is sent the offered one.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_runner_holding_another_incarnation_is_sent_the_offered_one() {
    let daemon = daemon_over(&store()).await;
    daemon.registry.offer(RUN, offered());
    let mut runner = dial(&daemon.channel, &attach_key(), hello_holding("0"))
        .await
        .unwrap();
    let _welcome = runner.down.message().await.unwrap().unwrap();
    mark(&daemon);
    let next = runner.down.message().await.unwrap().unwrap();
    assert_eq!(
        next.kind,
        Some(attach_response::Kind::LaunchContext(offered()))
    );
}

/// A runner's control stream is what keeps it live: the daemon holds the run's liveness while the Attach stream is open, and lets it go when the stream ends, whichever side ends it, and not before.
#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn a_runners_attach_stream_holds_its_liveness_until_it_ends() {
    let daemon = daemon_over(&store()).await;
    let runner = dial(&daemon.channel, &attach_key(), hello(SESSION))
        .await
        .unwrap();
    assert_eq!(daemon.heard.held_until(1).await, [format!("holding {RUN}")]);
    runner
        .up
        .send(AttachRequest {
            kind: Some(attach_request::Kind::Alive(Alive {})),
        })
        .await
        .unwrap();
    daemon.heard.until(1).await;
    assert_eq!(
        daemon.heard.holds.lock().unwrap().clone(),
        [format!("holding {RUN}")],
        "held while the stream is open"
    );
    drop(runner);
    assert_eq!(
        daemon.heard.held_until(2).await,
        [format!("holding {RUN}"), format!("released {RUN}")]
    );
}
