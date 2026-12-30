//! The new core as the daemon composes it, with a runner of the test's own (the run's application, its policy `ToDaemon`, its projectors
//! and its attachment), over the real connection: the person's door opens a one-off session; the start-maker makes the start; `ToRun`
//! begins the run in the runner once it is attached; a stop reaches it; what the run records reaches the session, and the lists and the
//! transcript through the projectors. The agent is said by the test: what `agent-driver` will do is the runner's half.

use std::sync::Arc;
use std::time::Duration;

use angzarr_coordinator::{
    Allowlist, Arrival, BodyKind, Credential, Exposure, Gate, Principal, Reach, Unauthenticated,
};
use angzarr_coordinator_grpc::DeclareArrival;
use angzarr_embedded::angzarr_bus::Backoff;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::command_handler_coordinator_service_server::CommandHandlerCoordinatorServiceServer;
use angzarr_embedded::markup::{AggregateRoot as _, DomainMessage};
use angzarr_embedded::v1::{
    component_descriptor, ComponentDescriptor, Cover, ProjectorDescriptor, Uuid,
};
use angzarr_embedded::{BoxFuture, Payload as _, Registry, Remote, SignedDuration, Spawn, Time};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_embedded_serve::{edge, reads, ServedApp};
use angzarr_store_sqlite::{connect, SqliteStore};
use daemon_node::new_core::{NewCore, NewCoreSettings};
use file_system::Fs;
use run_v2::default_run::DefaultRun;
use run_v2::domain::{BeginRun, RunClient, RunEvent, RunRoot, StopRun};
use runner_wire_grpc::{GrpcAsks, GrpcProjector, GrpcReports};
use session::domain::{SessionClient, SessionEvent, SessionRoot};
use session_app::{Admission, Making, Refused};
use test_dir::TestDir;
use tonic::service::Routes;
use words_v2::domain::{Ending, Place, Waits};
use worker_ports::{CallId, OpenSession, SessionOpened};

type Shop = App<Arc<SqliteStore>>;

const LIMIT: Duration = Duration::from_secs(10);
const SESSION: &str = "call-1";
const RUN: &str = "call-1.1";

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("a file system"))
}

struct Fake;

impl Making for Fake {
    fn admit(&self, _: &session::domain::StartWanted) -> Result<Admission, Refused> {
        Ok(Admission {
            program: "claude".into(),
            model: "haiku".into(),
            effort: String::new(),
            permissions: String::new(),
            guidance: vec![],
            commands: vec![],
            skills: vec![],
            hooks: vec![],
            denied: vec![],
            servers: vec![],
            place: Place::default(),
            waits: Waits {
                start: 120,
                stop: 10,
                settle: 60,
                first_retry: 5,
                longest_retry: 300,
                give_up_after: 3600,
            },
            program_titles: false,
            model_for_titles: false,
            missing: vec![],
        })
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

#[expect(
    clippy::disallowed_methods,
    reason = "a test's App on a store of its own, in its own directory"
)]
async fn runner_app(dir: &TestDir, record: &std::path::Path) -> (Arc<Shop>, Arc<GrpcAsks>, Routes) {
    let store = Arc::new(SqliteStore::over(
        connect::to_write(&dir.path().join("runner.db"), &connect::Settings::default())
            .await
            .expect("a store"),
    ));
    let mut registry = Registry::new();
    run_v2::register_run(&mut registry, DefaultRun::default).expect("registered");
    run_app::register_to_daemon(&mut registry, run_app::default_to_daemon::DefaultToDaemon)
        .expect("to daemon");
    registry
        .remote(
            "session",
            Remote::new(GrpcReports::for_session(fs(), record.to_owned(), SESSION)).limit(LIMIT),
        )
        .expect("the session is remote");
    for name in [session_views::LIST, session_views::TRANSCRIPT] {
        registry
            .described_projector(
                ComponentDescriptor {
                    name: name.to_owned(),
                    rules_version: "test-1".to_owned(),
                    kind: Some(component_descriptor::Kind::Projector(ProjectorDescriptor {
                        input_aggregates: vec!["run".to_owned()],
                    })),
                },
                GrpcProjector::for_session(fs(), record.to_owned(), SESSION, name),
            )
            .expect("the projector");
    }
    let app = Arc::new(
        App::builder(Arc::clone(&store), registry, TokioTime::new())
            .spawn_on(Arc::new(TokioSpawn::current()))
            .retry_on(held())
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
    let asks = Arc::new(
        GrpcAsks::for_session(fs(), record.to_owned(), SESSION).within(Duration::from_secs(5)),
    );
    (app, asks, routes)
}

/// The runner attaches, as a task that ends when the attachment does: it attaches again by calling this again.
fn attach(asks: &Arc<GrpcAsks>, routes: &Routes) -> tokio::task::JoinHandle<()> {
    let (asks, routes) = (Arc::clone(asks), routes.clone());
    tokio::spawn(async move {
        let _ = asks.attach(routes).await;
    })
}

fn held() -> Backoff {
    Backoff {
        initial: SignedDuration::from_millis(50),
        multiplier: 1.6,
        max: SignedDuration::from_millis(200),
        jitter: 0.0,
    }
}

struct Rig {
    dir: TestDir,
    core: NewCore,
    runner: Arc<Shop>,
    attached: tokio::task::JoinHandle<()>,
    asks: Arc<GrpcAsks>,
    routes: Routes,
    opened: SessionOpened,
    settings: Arc<dyn Fn() -> NewCoreSettings>,
}

async fn rig(name: &str) -> Rig {
    let dir = TestDir::new(name);
    let (file, doors) = (
        dir.path().join("sessions.db"),
        dir.path().join("session-doors"),
    );
    let settings: Arc<dyn Fn() -> NewCoreSettings> = Arc::new(move || {
        let next = std::sync::atomic::AtomicU8::new(1);
        NewCoreSettings {
            file: file.clone(),
            doors: doors.clone(),
            fs: fs(),
            entropy: Arc::new(move || {
                Ok([next.fetch_add(1, std::sync::atomic::Ordering::SeqCst); 32])
            }),
            making: Arc::new(Fake),
            held_retry: held(),
        }
    });
    let core = NewCore::start(settings()).await.expect("the new core");
    let opened = core
        .keeper()
        .open_session(
            CallId::from(SESSION),
            OpenSession {
                role: "default".into(),
                directory: "/work".into(),
                text: "check the tests".into(),
                degraded: false,
            },
        )
        .await
        .expect("opened");
    let (runner, asks, routes) = runner_app(&dir, &opened.record).await;
    let attached = attach(&asks, &routes);
    Rig {
        dir,
        core,
        runner,
        attached,
        asks,
        routes,
        opened,
        settings,
    }
}

impl Rig {
    async fn runner_events(&self) -> Vec<RunEvent> {
        self.runner
            .events(&run_cover())
            .await
            .unwrap_or_default()
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .filter_map(|any| RunEvent::from_any(any).ok())
            .collect()
    }

    async fn session_events(&self) -> Vec<SessionEvent> {
        let cover = Cover {
            aggregate: "session".to_owned(),
            root: Some(Uuid::from_bytes(worker_rules::session_root(SESSION))),
            edition: None,
        };
        self.core
            .app()
            .events(&cover)
            .await
            .unwrap_or_default()
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .filter_map(|any| SessionEvent::from_any(any).ok())
            .collect()
    }

    /// Both applications are quiet when nothing is owed to anybody: what was recorded has been told, begun, projected.
    async fn quiet(&self) {
        self.core.app().quiet().await;
        self.runner.quiet().await;
        self.core.app().quiet().await;
    }

    /// What the agent-driver will do, said by the test: the agent is prepared and started, a turn is given and answered.
    async fn script_turn(&self) {
        let client = || RunClient::new(Arc::clone(&self.runner));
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
            .conversation("conv-1".to_owned())
            .pid(1)
            .process_started(String::new())
            .send("started", LIMIT)
            .await
            .expect("started");
    }

    /// The daemon ends and is started again on the same file and the same records, and the runner attaches to it again.
    async fn restart(mut self) -> Rig {
        self.core.shutdown(Duration::ZERO).await;
        self.core = NewCore::start((self.settings)())
            .await
            .expect("started again");
        self.attached.abort();
        self.attached = attach(&self.asks, &self.routes);
        self
    }

    async fn end(self) {
        self.attached.abort();
        self.runner.shutdown(Duration::ZERO).await;
        self.core.shutdown(Duration::ZERO).await;
        drop(self.dir);
    }
}

fn count(events: &[RunEvent], f: fn(&RunEvent) -> bool) -> usize {
    events.iter().filter(|e| f(e)).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_one_off_request_begins_its_run_in_the_runner_that_attaches_and_the_list_shows_it() {
    let rig = rig("flow-begins").await;
    rig.quiet().await;
    let events = rig.runner_events().await;
    assert_eq!(count(&events, |e| matches!(e, RunEvent::RunBegun(_))), 1);
    let listed = rig.core.views().list().await.expect("the list");
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].session.as_str(), listed[0].run.as_str()),
        (SESSION, RUN)
    );
    assert_eq!(listed[0].state, "starting");
    assert!(rig.opened.record.is_absolute());
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_run_records_reaches_its_session_and_a_one_off_session_ends_with_its_run() {
    let rig = rig("flow-both-ways").await;
    rig.quiet().await;
    rig.script_turn().await;
    RunClient::new(Arc::clone(&rig.runner))
        .record_run_ended(RunRoot::of(Uuid::from_bytes(worker_rules::run_root(RUN))))
        .how(Ending::Exited)
        .code(0)
        .signal(0)
        .goes_on_as(String::new())
        .run(RUN.to_owned())
        .send("ended", LIMIT)
        .await
        .expect("ended");
    rig.quiet().await;
    let events = rig.session_events().await;
    let has = |f: fn(&SessionEvent) -> bool| events.iter().filter(|e| f(e)).count();
    assert_eq!(has(|e| matches!(e, SessionEvent::StartMade(_))), 1);
    assert_eq!(has(|e| matches!(e, SessionEvent::RunStarted(_))), 1);
    assert_eq!(has(|e| matches!(e, SessionEvent::RunEnded(_))), 1);
    assert_eq!(has(|e| matches!(e, SessionEvent::SessionEnded(_))), 1);
    let listed = rig.core.views().list().await.expect("the list");
    assert_eq!(
        (listed[0].state.as_str(), listed[0].how.as_str()),
        ("ended", "Exited")
    );
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_that_the_session_asks_reaches_the_run_once() {
    let rig = rig("flow-stops").await;
    rig.quiet().await;
    SessionClient::new(rig.core.app())
        .stop_session(SessionRoot::of(Uuid::from_bytes(
            worker_rules::session_root(SESSION),
        )))
        .until(angzarr_embedded::Timestamp::constant(60, 0))
        .send(Uuid::from_bytes([9; 16]), LIMIT)
        .await
        .expect("stopped");
    rig.quiet().await;
    let events = rig.runner_events().await;
    assert_eq!(count(&events, |e| matches!(e, RunEvent::StopAsked(_))), 1);
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_transcript_and_the_list_follow_the_turns_of_the_run() {
    let rig = rig("flow-transcript").await;
    rig.quiet().await;
    rig.script_turn().await;
    let client = || RunClient::new(Arc::clone(&rig.runner));
    let root = || RunRoot::of(Uuid::from_bytes(worker_rules::run_root(RUN)));
    client()
        .record_turn_started(root())
        .took(vec![SESSION.to_owned()])
        .typed(String::new())
        .send("turn-started", LIMIT)
        .await
        .expect("started");
    rig.quiet().await;
    assert_eq!(
        rig.core.views().list().await.expect("list")[0].state,
        "working"
    );
    client()
        .record_turn_ended(root())
        .how(words_v2::domain::TurnHow::Completed)
        .text("the tests pass".to_owned())
        .goes_on(false)
        .send("turn-ended", LIMIT)
        .await
        .expect("ended");
    rig.quiet().await;
    assert_eq!(
        rig.core.views().list().await.expect("list")[0].state,
        "idle"
    );
    let said = rig
        .core
        .views()
        .transcript(SESSION)
        .await
        .expect("transcript");
    assert!(
        said.iter()
            .any(|s| s.kind == "answer" && s.text == "the tests pass"),
        "{said:?}"
    );
    // What the turn settled is told to the session, which owes nothing any more.
    let events = rig.session_events().await;
    assert!(events
        .iter()
        .any(|e| matches!(e, SessionEvent::MessagesSettled(_))));
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_ends_before_the_run_is_begun_is_back_and_the_run_is_begun_once() {
    // The runner is not attached when the daemon ends: what was recorded waits, and is sent when the runner is there.
    let dir_name = "flow-killed-before";
    let rig = rig(dir_name).await;
    let rig = rig.restart().await;
    rig.quiet().await;
    assert_eq!(
        count(&rig.runner_events().await, |e| matches!(
            e,
            RunEvent::RunBegun(_)
        )),
        1
    );
    let events = rig.session_events().await;
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, SessionEvent::StartMade(_)))
            .count(),
        1,
        "the start was made once"
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, SessionEvent::SessionOpened(_)))
            .count(),
        1
    );
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_ends_after_the_run_began_begins_nothing_twice_and_the_stop_still_comes() {
    let rig = rig("flow-killed-after").await;
    rig.quiet().await;
    rig.script_turn().await;
    let rig = rig.restart().await;
    rig.quiet().await;
    assert_eq!(
        count(&rig.runner_events().await, |e| matches!(
            e,
            RunEvent::RunBegun(_)
        )),
        1
    );
    // The same call, made again after the restart, is the same session and the same answer, and opens nothing twice.
    let again = rig
        .core
        .keeper()
        .open_session(
            CallId::from(SESSION),
            OpenSession {
                role: "default".into(),
                directory: "/work".into(),
                text: "check the tests".into(),
                degraded: false,
            },
        )
        .await
        .expect("answered again");
    assert_eq!(again, rig.opened);
    SessionClient::new(rig.core.app())
        .stop_session(SessionRoot::of(Uuid::from_bytes(
            worker_rules::session_root(SESSION),
        )))
        .until(angzarr_embedded::Timestamp::constant(60, 0))
        .send(Uuid::from_bytes([9; 16]), LIMIT)
        .await
        .expect("stopped");
    rig.quiet().await;
    assert_eq!(
        count(&rig.runner_events().await, |e| matches!(
            e,
            RunEvent::StopAsked(_)
        )),
        1
    );
    assert_eq!(
        rig.session_events()
            .await
            .iter()
            .filter(|e| matches!(e, SessionEvent::SessionOpened(_)))
            .count(),
        1
    );
    rig.end().await;
}
