//! The new core's first hop, over the real connection: what a session records for its run reaches the run, which is in the runner's
//! own process and attached by the runner's own connection. The daemon's application holds `session` and its policies, the run is a
//! remote of it through the way to the runs; no stream, handler or table is the old core's.
//!
//! The test is the `start-maker` (it records the fact that a start was made) and the person's door (it opens the session); what it
//! proves is `ToRun` and `StopToRun`: a start that was made begins its run, a stop that was asked stops it, each once.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use angzarr_coordinator::{
    Allowlist, Arrival, BodyKind, Credential, Exposure, Gate, Principal, Reach, Unauthenticated,
};
use angzarr_coordinator_grpc::DeclareArrival;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::command_handler_coordinator_service_server::CommandHandlerCoordinatorServiceServer;
use angzarr_embedded::markup::{AggregateRoot as _, DomainMessage};
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{BoxFuture, Payload as _, Registry, Remote, Spawn, Time, Timestamp};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_embedded_serve::{edge, reads, ServedApp};
use angzarr_store_sqlite::{connect, SqliteStore};
use file_system::Fs;
use run_v2::default_run::DefaultRun;
use run_v2::domain::{BeginRun, RunClient, RunEvent, RunRoot, StopRun};
use runner_door::{
    angzarr_services, open_with, Attached, RunDoorKeys, SessionGate, ToRuns,
};
use runner_wire::{DaemonAnswers, Refusal, Who};
use runner_wire_grpc::{GrpcAsks, GrpcReports};
use session::default_session::DefaultSession;
use session::domain::{OpensAs, SessionClient, SessionEvent, SessionRoot};
use test_dir::TestDir;
use tonic::service::Routes;
use words_v2::domain::{Ending, Kind, Launch, Message, Opening, Place, Setup, StartWhy, Urgency, Waits};

type Shop = App<Arc<SqliteStore>>;

const LIMIT: Duration = Duration::from_secs(10);
/// A one-off request's session is named by its call, and its one run by the session's name [inferred].
const SESSION: &str = "call-1";
const RUN: &str = "call-1.1";

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("a file system"))
}

/// The daemon as far as this test goes: it answers no question of a runner.
struct Silent;

impl DaemonAnswers for Silent {
    fn what_to_start(
        &self,
        _: Who,
        _: runner_wire::wire::WhatToStart,
    ) -> futures::future::BoxFuture<'_, Result<runner_wire::ToStart, Refusal>> {
        unreachable!()
    }
    fn open_child(
        &self,
        _: Who,
        _: runner_wire::wire::OpenChild,
    ) -> futures::future::BoxFuture<'_, Result<runner_wire::wire::ChildOpened, Refusal>> {
        unreachable!()
    }
    fn send_message(
        &self,
        _: Who,
        _: runner_wire::wire::SendMessage,
    ) -> futures::future::BoxFuture<'_, Result<runner_wire::wire::Sent, Refusal>> {
        unreachable!()
    }
    fn stop_child(
        &self,
        _: Who,
        _: runner_wire::wire::StopChild,
    ) -> futures::future::BoxFuture<'_, Result<runner_wire::wire::ChildStopped, Refusal>> {
        unreachable!()
    }
    fn clear_child(
        &self,
        _: Who,
        _: runner_wire::wire::ClearChild,
    ) -> futures::future::BoxFuture<'_, Result<runner_wire::wire::ChildCleared, Refusal>> {
        unreachable!()
    }
    fn close_child(
        &self,
        _: Who,
        _: runner_wire::wire::CloseChild,
    ) -> futures::future::BoxFuture<'_, Result<runner_wire::wire::ChildClosed, Refusal>> {
        unreachable!()
    }
    fn list_workers(
        &self,
        _: Who,
    ) -> futures::future::BoxFuture<'_, Result<runner_wire::wire::Workers, Refusal>> {
        unreachable!()
    }
}

fn url<M: DomainMessage>() -> String {
    <M::Wire as prost::Name>::type_url()
}

/// What the runner lets the daemon send to its run: begin it and stop it.
struct TheDaemon;

impl Gate for TheDaemon {
    type Identity = ();

    fn identify<'a>(
        &'a self,
        _: Arrival,
        _: Option<&'a Credential>,
    ) -> BoxFuture<'a, Result<Principal<()>, Unauthenticated>> {
        let allowed = Allowlist::none()
            .send(BodyKind::Command, url::<BeginRun>())
            .send(BodyKind::Command, url::<StopRun>());
        Box::pin(std::future::ready(Ok(Principal::new((), allowed))))
    }

    fn owns(&self, _: &(), cover: &Cover) -> bool {
        cover.aggregate == "run"
    }
}

fn run_cover() -> Cover {
    Cover {
        aggregate: "run".to_owned(),
        root: Some(Uuid::from_bytes(worker_rules::run_root(RUN))),
        edition: None,
    }
}

fn session_cover() -> Cover {
    Cover {
        aggregate: "session".to_owned(),
        root: Some(Uuid::from_bytes(worker_rules::session_root(SESSION))),
        edition: None,
    }
}

async fn store(dir: &TestDir, name: &str) -> Arc<SqliteStore> {
    Arc::new(SqliteStore::over(
        connect::to_write(
            &dir.path().join(format!("{name}.db")),
            &connect::Settings::default(),
        )
        .await
        .expect("a store"),
    ))
}

/// The runner: an application with `run`, served to whoever its attachment reaches, attached as `worker`.
struct Runner {
    app: Arc<Shop>,
    attached: tokio::task::JoinHandle<()>,
}

#[expect(
    clippy::disallowed_methods,
    reason = "a test's App on a store of its own, in its own directory"
)]
async fn runner(dir: &TestDir, door: &runner_door::RunnersDoor) -> Runner {
    let store = store(dir, "runner").await;
    let mut registry = Registry::new();
    run_v2::register_run(&mut registry, DefaultRun::default).expect("registered");
    run_app::register_to_daemon(&mut registry, run_app::default_to_daemon::DefaultToDaemon)
        .expect("to daemon");
    // What the policy sends to the session goes to the daemon over the runner's own connection, as the run's key says.
    registry
        .remote(
            "session",
            Remote::new(GrpcReports::for_session(
                fs(),
                dir.path().join("runners").join(format!("{RUN}.door")),
                SESSION,
            ))
            .limit(LIMIT),
        )
        .expect("the session is remote");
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
    let routes = Routes::new(DeclareArrival::new(
        CommandHandlerCoordinatorServiceServer::new(served)
            .max_decoding_message_size(runner_wire::MAX_MESSAGE)
            .max_encoding_message_size(runner_wire::MAX_MESSAGE),
        Arrival::Loopback,
    ));
    let asks = GrpcAsks::for_session(
        fs(),
        dir.path().join("runners").join(format!("{RUN}.door")),
        SESSION,
    )
    .within(Duration::from_secs(5));
    let attached = tokio::spawn(async move {
        let _ = asks.attach(routes).await;
    });
    door.attached().attachment_after(RUN, 1).await;
    Runner { app, attached }
}

impl Runner {
    async fn events(&self) -> Vec<String> {
        self.app
            .events(&run_cover())
            .await
            .unwrap_or_default()
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .filter_map(|any| RunEvent::from_any(any).ok())
            .map(|e| format!("{e:?}").split('(').next().unwrap_or("").to_owned())
            .collect()
    }
}

struct Daemon {
    app: Arc<Shop>,
}

impl Daemon {
    async fn events(&self) -> Vec<SessionEvent> {
        self.app
            .events(&session_cover())
            .await
            .unwrap_or_default()
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .filter_map(|any| SessionEvent::from_any(any).ok())
            .collect()
    }

    fn client(&self) -> SessionClient {
        SessionClient::new(Arc::clone(&self.app))
    }
}

fn root() -> SessionRoot {
    SessionRoot::of(Uuid::from_bytes(worker_rules::session_root(SESSION)))
}

fn id(n: u8) -> Uuid {
    Uuid::from_bytes([n; 16])
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::constant(seconds, 0)
}

fn opening() -> Opening {
    Opening {
        name: SESSION.to_owned(),
        worker: String::new(),
        kind: Kind::OneOff,
        role: "default".to_owned(),
        orchestrator: String::new(),
        orchestrator_in_container: false,
        project: "/work".to_owned(),
        directory: "/work".to_owned(),
        own_directory: true,
        branch: String::new(),
    }
}

fn launch() -> Launch {
    Launch {
        run: String::new(),
        why: StartWhy::First,
        conversation: String::new(),
        owed: vec![],
        given_before: vec![],
        guidance: vec![],
        commands: vec![],
        skills: vec![],
        hooks: vec![],
        denied: vec![],
        servers: vec![],
        program: "claude".to_owned(),
        model: String::new(),
        effort: String::new(),
        permissions: String::new(),
        resumes_cut_turn: false,
        program_titles: false,
        model_for_titles: false,
        place: Place::default(),
        waits: Waits {
            start: 120,
            stop: 10,
            settle: 60,
            first_retry: 5,
            longest_retry: 300,
            give_up_after: 3600,
        },
        missing: vec![],
        ways: vec![],
        titled: false,
        project_gave: vec![],
        opening: opening(),
    }
}

/// A daemon on the new core with a door, and a runner attached to it for the run `RUN`.
#[expect(
    clippy::disallowed_methods,
    reason = "a test's App on a store of its own, in its own directory"
)]
async fn rig(name: &str) -> (TestDir, runner_door::RunnersDoor, Daemon, Runner) {
    let dir = TestDir::new(name);
    let next = Arc::new(AtomicU32::new(1));
    let keys = Arc::new(RunDoorKeys::new(
        fs(),
        dir.path().join("runners"),
        Arc::new(move || Ok([u8::try_from(next.fetch_add(1, Ordering::SeqCst)).unwrap(); 32])),
        1,
    ));
    // As the daemon does: the way to the runs is made over the runners that attach, before the door that they attach to; the door
    // needs the application, which needs the way.
    let attached = Attached::new();
    let mut registry = Registry::new();
    session::register_session(&mut registry, DefaultSession::default).expect("session");
    session_app::register_to_run(&mut registry, session_app::default_to_run::DefaultToRun)
        .expect("to run");
    session_app::register_stop_to_run(
        &mut registry,
        session_app::default_stop_to_run::DefaultStopToRun,
    )
    .expect("stop to run");
    registry
        .remote(
            "run",
            Remote::new(ToRuns::new(attached.clone(), Arc::new(|_: &[u8]| false))).limit(LIMIT),
        )
        .expect("the run is remote");
    let daemon_store = store(&dir, "daemon").await;
    let app = Arc::new(
        App::builder(Arc::clone(&daemon_store), registry, TokioTime::new())
            .spawn_on(Arc::new(TokioSpawn::current()))
            .exposed(Exposure::new([("session", Reach::Loopback)]))
            .start()
            .await
            .expect("the daemon's app"),
    );
    let spawn: Arc<dyn Spawn> = Arc::new(TokioSpawn::current());
    let time: Arc<dyn Time> = Arc::new(TokioTime::new());
    let served = edge(
        ServedApp::new(Arc::clone(&app)),
        reads(Arc::clone(&daemon_store), app.exposure().clone(), &app),
        SessionGate(keys.keys()),
        spawn,
        time,
    );
    let door = open_with(
        attached,
        keys.keys(),
        Arc::new(Silent),
        SystemTime::now(),
        |b| angzarr_services(b, served),
    )
    .await
    .expect("a door");
    keys.opened(&door.endpoint(), door.cert().clone())
        .expect("records");
    keys.ensure_session_key(SESSION, RUN).expect("a key");
    let runner = runner(&dir, &door).await;
    (dir, door, Daemon { app }, runner)
}

/// What the person's door does for a one-off request: opens its session, which starts at once with the request.
async fn open_session(daemon: &Daemon) {
    daemon
        .client()
        .open_session(root())
        .opening(opening())
        .setup(Setup {
            program: "claude".to_owned(),
            model: String::new(),
            effort: String::new(),
            permissions: String::new(),
            project_gave: vec![],
        })
        .title(String::new())
        .messages(vec![Message {
            id: SESSION.to_owned(),
            text: "check the tests".to_owned(),
            urgency: Urgency::Wake,
            from: "you".to_owned(),
            accepted: at(1),
            may_wake: true,
        }])
        .yes(false)
        .may_miss(false)
        .opens_as(OpensAs::AtOnce)
        .until(at(60))
        .run_goes_on(String::new())
        .send(id(1), LIMIT)
        .await
        .expect("opened");
}

/// What `start-maker` does: the start that the session wants is made.
async fn make_start(daemon: &Daemon) {
    daemon
        .client()
        .record_start_made(root())
        .run(RUN.to_owned())
        .launch(launch())
        .send("start-made-1", LIMIT)
        .await
        .expect("recorded");
}

async fn end(dir: TestDir, door: runner_door::RunnersDoor, daemon: Daemon, runner: Runner) {
    runner.attached.abort();
    runner.app.shutdown(Duration::ZERO).await;
    let _ = daemon.app.shutdown(Duration::ZERO).await;
    door.stop_within(Duration::from_secs(1))
        .await
        .expect("stopped");
    drop(dir);
}

fn count(events: &[String], name: &str) -> usize {
    events.iter().filter(|e| *e == name).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_was_made_begins_its_run_in_the_runner_once() {
    let (dir, door, daemon, runner) = rig("session-begins").await;
    open_session(&daemon).await;
    make_start(&daemon).await;
    daemon.app.quiet().await;
    assert_eq!(count(&runner.events().await, "RunBegun"), 1);
    // The same fact twice is one start; the run is begun once.
    make_start(&daemon).await;
    daemon.app.quiet().await;
    assert_eq!(count(&runner.events().await, "RunBegun"), 1);
    let made = |events: &[SessionEvent]| {
        events
            .iter()
            .filter(|e| matches!(e, SessionEvent::StartMade(_)))
            .count()
    };
    assert_eq!(made(&daemon.events().await), 1, "recorded once");
    end(dir, door, daemon, runner).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_that_the_session_asked_is_asked_of_its_run_once() {
    let (dir, door, daemon, runner) = rig("session-stops").await;
    open_session(&daemon).await;
    make_start(&daemon).await;
    daemon.app.quiet().await;
    daemon
        .client()
        .stop_session(root())
        .until(at(70))
        .send(id(2), LIMIT)
        .await
        .expect("stopped");
    daemon.app.quiet().await;
    assert_eq!(count(&runner.events().await, "StopAsked"), 1);
    end(dir, door, daemon, runner).await;
}

/// What the agent-driver will do, said by the test: the agent is prepared and started, and the run ends.
async fn script_agent(runner: &Runner, conversation: &str, how: Ending) {
    let client = || RunClient::new(Arc::clone(&runner.app));
    let root = || RunRoot::of(Uuid::from_bytes(worker_rules::run_root(RUN)));
    client()
        .record_prepared(root())
        .servers(vec![])
        .held(vec![])
        .answered(vec![])
        .differs(vec![])
        .send("prepared", LIMIT)
        .await
        .expect("prepared");
    client()
        .record_agent_started(root())
        .conversation(conversation.to_owned())
        .pid(1)
        .process_started(String::new())
        .send("started", LIMIT)
        .await
        .expect("started");
    client()
        .record_run_ended(root())
        .how(how)
        .code(0)
        .signal(0)
        .goes_on_as(String::new())
        .run(RUN.to_owned())
        .send("ended", LIMIT)
        .await
        .expect("ended");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_run_records_reaches_its_session_and_a_one_off_request_ends_with_its_run() {
    let (dir, door, daemon, runner) = rig("session-both-ways").await;
    open_session(&daemon).await;
    make_start(&daemon).await;
    daemon.app.quiet().await;
    script_agent(&runner, "conv-1", Ending::Exited).await;
    // Both applications are quiet when nothing is owed: the runner has told what it recorded, and the daemon has recorded it.
    runner.app.quiet().await;
    daemon.app.quiet().await;
    let events = daemon.events().await;
    let has = |f: fn(&SessionEvent) -> bool| events.iter().filter(|e| f(e)).count();
    assert_eq!(has(|e| matches!(e, SessionEvent::RunStarted(_))), 1);
    assert_eq!(has(|e| matches!(e, SessionEvent::RunEnded(_))), 1);
    assert_eq!(has(|e| matches!(e, SessionEvent::SessionEnded(_))), 1);
    end(dir, door, daemon, runner).await;
}
