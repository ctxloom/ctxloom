//! The daemon reaches a runner over the runner's own connection: the runner opens one `Attach` call at the door, serves angzarr's
//! coordinator inside it as an HTTP/2 server, and the daemon's generated client calls it (`Registry::remote("run", ..)`). A command
//! arrives and its answer returns; cut in the middle and sent again it counts once; 56 MiB pass; a second attachment of a worker
//! replaces the first; a key speaks for its own worker alone; a command that waits for one runner holds up no other.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use angzarr_coordinator::{
    Allowlist, Arrival, BodyKind, Credential, Exposure, Gate, Principal, Reach, Unauthenticated,
};
use angzarr_coordinator_grpc::DeclareArrival;
use angzarr_proto_status::call::{unavailable, TRANSPORT};
use angzarr_embedded::angzarr_proto_transport_distributed::v1::command_handler_coordinator_service_client::CommandHandlerCoordinatorServiceClient;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::command_handler_coordinator_service_server::{
    CommandHandlerCoordinatorService as ServedCoordinator, CommandHandlerCoordinatorServiceServer,
};
use angzarr_embedded::angzarr_proto_transport_distributed::v1::{
    Accepted, AcceptedSync, CommandResult, CommandSyncResult, HandleSyncRequest, RecordSyncRequest,
};
use angzarr_embedded::markup::{AggregateRoot as _, DomainMessage};
use angzarr_embedded::Payload as _;
use worker_ports::RunDoor as _;
use angzarr_embedded::v1::{CommandBook, Cover, ReferenceBook, Uuid};
use angzarr_embedded::{
    BoxFuture, CodedError, CommandHandlerCoordinatorService, Deadline, Registry, Remote, Spawn, Time,
};
use angzarr_embedded_host::{App, RemoteCoordinator, TokioSpawn, TokioTime};
use angzarr_embedded_serve::{edge, reads, ServedApp};
use angzarr_store_sqlite::{connect, SqliteStore};
use file_system::Fs;
use runner_door::{open, Attached, RunDoorKeys, RunnersDoor};
use runner_wire::{AskError, DaemonAnswers, Refusal, Who};
use runner_wire_grpc::GrpcAsks;
use run::default_run::DefaultRun;
use run::domain::{PostMessage, RunClient, RunEvent, RunRoot, StopRun};
use test_dir::TestDir;
use tokio::sync::Notify;
use tonic::service::Routes;
use words::domain::{Text, Way};

type Shop = App<Arc<SqliteStore>>;

const LIMIT: Duration = Duration::from_secs(10);

/// The daemon as far as these tests go: it answers no question.
struct Silent;

macro_rules! no {
    ($name:ident, $ask:ty, $answer:ty) => {
        fn $name(
            &self,
            _: Who,
            _: $ask,
        ) -> futures::future::BoxFuture<'_, Result<$answer, Refusal>> {
            unreachable!()
        }
    };
}

impl DaemonAnswers for Silent {
    no!(
        what_to_start,
        runner_wire::wire::WhatToStart,
        runner_wire::ToStart
    );
    no!(
        open_child,
        runner_wire::wire::OpenChild,
        runner_wire::wire::ChildOpened
    );
    no!(
        send_message,
        runner_wire::wire::SendMessage,
        runner_wire::wire::Sent
    );
    no!(
        stop_child,
        runner_wire::wire::StopChild,
        runner_wire::wire::ChildStopped
    );
    no!(
        clear_child,
        runner_wire::wire::ClearChild,
        runner_wire::wire::ChildCleared
    );
    no!(
        close_child,
        runner_wire::wire::CloseChild,
        runner_wire::wire::ChildClosed
    );
    fn list_workers(
        &self,
        _: Who,
    ) -> futures::future::BoxFuture<'_, Result<runner_wire::wire::Workers, Refusal>> {
        unreachable!()
    }
}

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).expect("a file system"))
}

fn url<M: DomainMessage>() -> String {
    <M::Wire as prost::Name>::type_url()
}

/// The runner's gate for the daemon that called it: the connection was made by the runner to the one door whose certificate its record
/// pins, so this is the daemon; it may send the commands that a daemon sends to a run, and read nothing.
struct TheDaemon;

impl Gate for TheDaemon {
    type Identity = ();

    fn identify<'a>(
        &'a self,
        _: Arrival,
        _: Option<&'a Credential>,
    ) -> BoxFuture<'a, Result<Principal<()>, Unauthenticated>> {
        let allowed = Allowlist::none()
            .send(BodyKind::Command, url::<StopRun>())
            .send(BodyKind::Command, url::<PostMessage>());
        Box::pin(std::future::ready(Ok(Principal::new((), allowed))))
    }

    fn owns(&self, _: &(), cover: &Cover) -> bool {
        cover.aggregate == "run"
    }
}

/// What the test does to a command that the runner has handled: it says so, and waits to be let go before the answer leaves.
#[derive(Default)]
struct Block {
    reached: Notify,
    release: Notify,
}

/// The runner's coordinator as the test holds it: what is asked of it, the biggest command it was given, and a command that is held
/// after it was decided and before its answer is sent.
#[derive(Clone)]
struct Hold<T> {
    inner: T,
    block: Arc<Mutex<Option<Arc<Block>>>>,
    biggest: Arc<AtomicUsize>,
}

#[tonic::async_trait]
impl<T: ServedCoordinator> ServedCoordinator for Hold<T> {
    async fn handle(
        &self,
        request: tonic::Request<CommandBook>,
    ) -> Result<tonic::Response<CommandResult>, tonic::Status> {
        self.biggest.fetch_max(
            prost::Message::encoded_len(request.get_ref()),
            Ordering::SeqCst,
        );
        let answered = self.inner.handle(request).await;
        let block = self.block.lock().unwrap().clone();
        if let Some(block) = block {
            block.reached.notify_one();
            block.release.notified().await;
        }
        answered
    }
    async fn handle_sync(
        &self,
        request: tonic::Request<HandleSyncRequest>,
    ) -> Result<tonic::Response<CommandSyncResult>, tonic::Status> {
        self.inner.handle_sync(request).await
    }
    async fn record(
        &self,
        request: tonic::Request<ReferenceBook>,
    ) -> Result<tonic::Response<Accepted>, tonic::Status> {
        self.inner.record(request).await
    }
    async fn record_sync(
        &self,
        request: tonic::Request<RecordSyncRequest>,
    ) -> Result<tonic::Response<AcceptedSync>, tonic::Status> {
        self.inner.record_sync(request).await
    }
}

fn run_cover(run: &str) -> Cover {
    Cover {
        aggregate: "run".to_owned(),
        root: Some(Uuid::from_bytes(worker_rules::run_root(run))),
        edition: None,
    }
}

/// One runner: its own application on its own store, serving its coordinator to whoever attached it calls, and attached as `worker`.
struct Runner {
    run: String,
    app: Arc<Shop>,
    asks: Arc<GrpcAsks>,
    routes: Routes,
    block: Arc<Mutex<Option<Arc<Block>>>>,
    biggest: Arc<AtomicUsize>,
}

#[expect(
    clippy::disallowed_methods,
    reason = "a test's App on a store of its own, in its own directory"
)]
async fn runner(dir: &TestDir, worker: &str, run: &str) -> Runner {
    let store = Arc::new(SqliteStore::over(
        connect::to_write(
            &dir.path().join(format!("{run}.db")),
            &connect::Settings::default(),
        )
        .await
        .expect("a store"),
    ));
    let mut registry = Registry::new();
    run::register_run(&mut registry, DefaultRun::default).expect("registered");
    let app = Arc::new(
        App::builder(Arc::clone(&store), registry, TokioTime::new())
            .spawn_on(Arc::new(TokioSpawn::current()))
            .exposed(Exposure::new([("run", Reach::Loopback)]))
            .start()
            .await
            .expect("the runner's app"),
    );
    let spawn: Arc<dyn Spawn> = Arc::new(TokioSpawn::current());
    let time: Arc<dyn Time> = Arc::new(TokioTime::new());
    let served = edge(
        ServedApp::new(Arc::clone(&app)),
        reads(Arc::clone(&store), app.exposure().clone(), &app),
        TheDaemon,
        spawn,
        time,
    );
    let block = Arc::new(Mutex::new(None));
    let biggest = Arc::new(AtomicUsize::new(0));
    let hold = Hold {
        inner: served,
        block: Arc::clone(&block),
        biggest: Arc::clone(&biggest),
    };
    let routes = Routes::new(DeclareArrival::new(
        CommandHandlerCoordinatorServiceServer::new(hold)
            .max_decoding_message_size(runner_wire::MAX_MESSAGE)
            .max_encoding_message_size(runner_wire::MAX_MESSAGE),
        Arrival::Loopback,
    ));
    let asks = Arc::new(
        GrpcAsks::new(
            fs(),
            dir.path().join("runners").join(format!("{run}.door")),
            worker,
        )
        .within(Duration::from_secs(5)),
    );
    Runner {
        run: run.to_owned(),
        app,
        asks,
        routes,
        block,
        biggest,
    }
}

impl Runner {
    /// Attaches, as a task that ends when the attachment does.
    fn attach(&self) -> tokio::task::JoinHandle<Result<(), AskError>> {
        let (asks, routes) = (Arc::clone(&self.asks), self.routes.clone());
        tokio::spawn(async move { asks.attach(routes).await })
    }

    /// Holds the next command after it is decided, until released.
    fn hold(&self) -> Arc<Block> {
        let block = Arc::new(Block::default());
        *self.block.lock().unwrap() = Some(Arc::clone(&block));
        block
    }

    fn let_go(&self) {
        *self.block.lock().unwrap() = None;
    }

    /// The names of the events of the run's stream, in order.
    async fn events(&self) -> Vec<String> {
        self.app
            .events(&run_cover(&self.run))
            .await
            .unwrap_or_default()
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .filter_map(|any| RunEvent::from_any(any).ok())
            .map(|e| format!("{e:?}").split('(').next().unwrap_or("").to_owned())
            .collect()
    }
}

/// What the daemon sends a run through: the runner that holds it, by the worker the run belongs to, over that runner's attachment.
struct ToRunner {
    attached: Attached,
    workers: BTreeMap<Vec<u8>, String>,
}

impl ToRunner {
    fn port(
        &self,
        cover: Option<&Cover>,
    ) -> Result<RemoteCoordinator<tonic::transport::Channel>, CodedError> {
        let root = cover
            .and_then(|c| c.root.as_ref())
            .map(|r| r.value.to_vec())
            .unwrap_or_default();
        let channel = self
            .workers
            .get(&root)
            .and_then(|worker| self.attached.runner(worker))
            .ok_or_else(|| unavailable("run", TRANSPORT))?;
        Ok(RemoteCoordinator::new(
            "run",
            CommandHandlerCoordinatorServiceClient::new(channel)
                .max_decoding_message_size(runner_wire::MAX_MESSAGE)
                .max_encoding_message_size(runner_wire::MAX_MESSAGE),
            Arc::new(TokioTime::new()),
        ))
    }
}

impl CommandHandlerCoordinatorService for ToRunner {
    fn handle<'a>(
        &'a self,
        book: &'a CommandBook,
        deadline: Deadline,
    ) -> BoxFuture<'a, Result<CommandResult, CodedError>> {
        Box::pin(async move { self.port(book.cover.as_ref())?.handle(book, deadline).await })
    }
    fn handle_sync<'a>(
        &'a self,
        request: &'a HandleSyncRequest,
        deadline: Deadline,
    ) -> BoxFuture<'a, Result<CommandSyncResult, CodedError>> {
        Box::pin(async move {
            let cover = request.command.as_ref().and_then(|c| c.cover.as_ref());
            self.port(cover)?.handle_sync(request, deadline).await
        })
    }
    fn record<'a>(
        &'a self,
        book: &'a ReferenceBook,
        deadline: Deadline,
    ) -> BoxFuture<'a, Result<Accepted, CodedError>> {
        Box::pin(async move { self.port(book.cover.as_ref())?.record(book, deadline).await })
    }
    fn record_sync<'a>(
        &'a self,
        request: &'a RecordSyncRequest,
        deadline: Deadline,
    ) -> BoxFuture<'a, Result<AcceptedSync, CodedError>> {
        Box::pin(async move {
            let cover = request.fact.as_ref().and_then(|c| c.cover.as_ref());
            self.port(cover)?.record_sync(request, deadline).await
        })
    }
}

struct Rig {
    dir: TestDir,
    door: RunnersDoor,
    daemon: Arc<Shop>,
}

/// A daemon with a door, and the runs `runs` (worker, run) of it: each with its key, and its stream reached over its worker's attachment.
#[expect(
    clippy::disallowed_methods,
    reason = "a test's App on a store of its own, in its own directory"
)]
async fn rig(name: &str, runs: &[(&str, &str)]) -> Rig {
    let dir = TestDir::new(name);
    let next = Arc::new(AtomicU32::new(1));
    let keys = Arc::new(RunDoorKeys::new(
        fs(),
        dir.path().join("runners"),
        Arc::new(move || Ok([u8::try_from(next.fetch_add(1, Ordering::SeqCst)).unwrap(); 32])),
        1,
    ));
    let door = open(keys.keys(), Arc::new(Silent), SystemTime::now(), |b| b)
        .await
        .expect("a door");
    keys.opened(&door.endpoint(), door.cert().clone())
        .expect("records");
    for (worker, run) in runs {
        keys.ensure_key(worker, run).expect("a key");
    }
    let workers = runs
        .iter()
        .map(|(worker, run)| (worker_rules::run_root(run).to_vec(), (*worker).to_owned()))
        .collect();
    let mut registry = Registry::new();
    registry
        .remote(
            "run",
            Remote::new(ToRunner {
                attached: door.attached().clone(),
                workers,
            })
            .limit(LIMIT),
        )
        .expect("the run is remote");
    let store = Arc::new(SqliteStore::over(
        connect::to_write(&dir.path().join("daemon.db"), &connect::Settings::default())
            .await
            .expect("a store"),
    ));
    let daemon = Arc::new(
        App::builder(store, registry, TokioTime::new())
            .spawn_on(Arc::new(TokioSpawn::current()))
            .start()
            .await
            .expect("the daemon's app"),
    );
    Rig { dir, door, daemon }
}

impl Rig {
    async fn stop(&self, run: &str, id: Uuid) -> Result<(), String> {
        RunClient::new(Arc::clone(&self.daemon))
            .stop_run(RunRoot::of(Uuid::from_bytes(worker_rules::run_root(run))))
            .send(id, LIMIT)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    async fn close(self, runners: &[&Runner]) {
        for runner in runners {
            runner.app.shutdown(Duration::ZERO).await;
        }
        let _ = self.daemon.shutdown(Duration::ZERO).await;
        self.door
            .stop_within(Duration::from_secs(1))
            .await
            .expect("stopped");
        drop(self.dir);
    }
}

fn id(n: u8) -> Uuid {
    Uuid::from_bytes([n; 16])
}

fn count(events: &[String], name: &str) -> usize {
    events.iter().filter(|e| *e == name).count()
}

const A: (&str, &str) = ("amber-quiet-heron", "amber-quiet-heron.1");
const B: (&str, &str) = ("brisk-copper-moth", "brisk-copper-moth.1");

/// A command of the daemon arrives at the runner that attached, and the answer returns.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_arrives_over_the_runners_own_connection_and_its_answer_returns() {
    let rig = rig("attach-arrives", &[A]).await;
    let a = runner(&rig.dir, A.0, A.1).await;
    let task = a.attach();
    rig.door.attached().attachment_after(A.0, 1).await;
    rig.stop(A.1, id(1)).await.expect("sent and answered");
    assert_eq!(count(&a.events().await, "StopAsked"), 1);
    task.abort();
    rig.close(&[&a]).await;
}

/// Nobody attached: the call fails as one that did not arrive (the kind that angzarr holds and tries again), and nothing was decided.
#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_is_not_attached_fails_a_command_as_one_that_did_not_arrive() {
    let rig = rig("attach-away", &[A]).await;
    let a = runner(&rig.dir, A.0, A.1).await;
    let away = rig.stop(A.1, id(1)).await.expect_err("nobody there");
    assert!(away.contains("HANDLER_UNAVAILABLE"), "{away}");
    assert_eq!(count(&a.events().await, "StopAsked"), 0);
    rig.close(&[&a]).await;
}

/// The connection is cut after the runner decided the command and before its answer left: the daemon's call fails, the runner attaches
/// again, the daemon sends the same command under the same id, and the run has it once.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_cut_in_the_middle_and_sent_again_counts_once() {
    let rig = rig("attach-cut", &[A]).await;
    let a = runner(&rig.dir, A.0, A.1).await;
    let held = a.hold();
    let first = a.attach();
    let number = rig.door.attached().attachment_after(A.0, 1).await;
    let daemon = Arc::clone(&rig.daemon);
    let sent = tokio::spawn(async move {
        RunClient::new(daemon)
            .stop_run(RunRoot::of(Uuid::from_bytes(worker_rules::run_root(A.1))))
            .send(id(1), LIMIT)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    });
    held.reached.notified().await;
    // The command is decided and recorded; its answer has not left. The connection is cut here.
    first.abort();
    let failed = sent.await.expect("the task").expect_err("cut");
    assert!(failed.contains("HANDLER_UNAVAILABLE"), "{failed}");
    assert_eq!(
        count(&a.events().await, "StopAsked"),
        1,
        "decided once already"
    );
    a.let_go();
    let second = a.attach();
    rig.door.attached().attachment_after(A.0, number + 1).await;
    rig.stop(A.1, id(1)).await.expect("sent again, answered");
    assert_eq!(count(&a.events().await, "StopAsked"), 1, "counted once");
    second.abort();
    rig.close(&[&a]).await;
}

/// A command of 56 MiB crosses, as one message of the call that carries it.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_of_fifty_six_mebibytes_crosses() {
    let rig = rig("attach-big", &[A]).await;
    let a = runner(&rig.dir, A.0, A.1).await;
    let task = a.attach();
    rig.door.attached().attachment_after(A.0, 1).await;
    let size = 56 * 1024 * 1024;
    RunClient::new(Arc::clone(&rig.daemon))
        .post_message(RunRoot::of(Uuid::from_bytes(worker_rules::run_root(A.1))))
        .text(Text {
            id: "m1".into(),
            text: "x".repeat(size),
            way: Way::Wake,
            from: "daemon".into(),
            retry: false,
        })
        .send(id(2), LIMIT)
        .await
        .expect("answered");
    assert!(a.biggest.load(Ordering::SeqCst) > size);
    task.abort();
    rig.close(&[&a]).await;
}

/// A second attachment of the same worker replaces the first: the first ends, and commands go by the second.
#[tokio::test(flavor = "multi_thread")]
async fn a_second_connection_of_the_same_runner_replaces_the_first() {
    let rig = rig("attach-replaced", &[A]).await;
    let a = runner(&rig.dir, A.0, A.1).await;
    let first = a.attach();
    let one = rig.door.attached().attachment_after(A.0, 1).await;
    let second = a.attach();
    let two = rig.door.attached().attachment_after(A.0, one + 1).await;
    assert!(two > one);
    // The first has ended by itself: the daemon let go of it.
    let ended = tokio::time::timeout(LIMIT, first).await.expect("it ends");
    assert!(ended.is_ok());
    rig.stop(A.1, id(1)).await.expect("by the second");
    assert_eq!(count(&a.events().await, "StopAsked"), 1);
    assert_eq!(rig.door.attached().attachment(A.0), Some(two));
    second.abort();
    rig.close(&[&a]).await;
}

/// A key speaks for its own worker: B's attachment is B's, never A's, and a command for A's run does not reach B.
#[tokio::test(flavor = "multi_thread")]
async fn a_connection_with_the_key_of_another_run_speaks_for_no_other() {
    let rig = rig("attach-keys", &[A, B]).await;
    let (a, b) = (
        runner(&rig.dir, A.0, A.1).await,
        runner(&rig.dir, B.0, B.1).await,
    );
    let only_b = b.attach();
    rig.door.attached().attachment_after(B.0, 1).await;
    assert!(rig.door.attached().runner(A.0).is_none(), "B is not A");
    let refused = rig.stop(A.1, id(3)).await.expect_err("A is not attached");
    assert!(refused.contains("HANDLER_UNAVAILABLE"), "{refused}");
    assert_eq!(count(&b.events().await, "StopAsked"), 0);
    let task = a.attach();
    rig.door.attached().attachment_after(A.0, 1).await;
    rig.stop(A.1, id(3)).await.expect("A");
    assert_eq!(count(&a.events().await, "StopAsked"), 1);
    assert_eq!(
        count(&b.events().await, "StopAsked"),
        0,
        "A's command is not B's"
    );
    task.abort();
    only_b.abort();
    rig.close(&[&a, &b]).await;
}

/// A command that waits for one runner holds up no other runner.
#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_waits_for_one_runner_holds_up_no_other() {
    let rig = rig("attach-waiting", &[A, B]).await;
    let (a, b) = (
        runner(&rig.dir, A.0, A.1).await,
        runner(&rig.dir, B.0, B.1).await,
    );
    let held = a.hold();
    let (task_a, task_b) = (a.attach(), b.attach());
    rig.door.attached().attachment_after(A.0, 1).await;
    rig.door.attached().attachment_after(B.0, 1).await;
    let daemon = Arc::clone(&rig.daemon);
    let waiting = tokio::spawn(async move {
        RunClient::new(daemon)
            .stop_run(RunRoot::of(Uuid::from_bytes(worker_rules::run_root(A.1))))
            .send(id(3), LIMIT)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    });
    held.reached.notified().await;
    // A's command is held at A's runner; B's goes through.
    rig.stop(B.1, id(4)).await.expect("B is not held up");
    assert_eq!(count(&b.events().await, "StopAsked"), 1);
    assert!(!waiting.is_finished(), "A's command still waits");
    held.release.notify_one();
    waiting
        .await
        .expect("the task")
        .expect("A answered when let go");
    task_a.abort();
    task_b.abort();
    rig.close(&[&a, &b]).await;
}
