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
/// The short time that runners have, after a start of the daemon, to connect before the time of a start counts.
const CONNECT_WAIT: Duration = Duration::from_secs(30);
const SESSION: &str = "call-1";
const RUN: &str = "call-1.1";

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("a file system"))
}

struct Fake;

impl Fake {
    fn boxed() -> Arc<dyn Making> {
        Arc::new(Fake)
    }
}

impl Making for Fake {
    fn admit(&self, _: &session::domain::StartWanted) -> Result<Admission, Refused> {
        Ok(Admission {
            ways: Vec::new(),
            library_home: String::new(),
            leave_out: Vec::new(),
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
                ask: 0,
            },
            program_titles: false,
            model_for_titles: false,
            missing: vec![],
            trusted: false,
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
            .send(BodyKind::Command, url::<StopRun>())
            .send(BodyKind::Command, url::<run_v2::domain::PostMessage>())
            .send(BodyKind::Fact, url::<run_v2::domain::RecordAskAnswered>());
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
    registry
        .with(run_v2::adapters::Run(DefaultRun::default()))
        .expect("registered");
    registry
        .with(run_app::adapters::ToDaemon(
            run_app::default_to_daemon::DefaultToDaemon,
        ))
        .expect("to daemon");
    registry
        .remote(
            "session",
            Remote::new(GrpcReports::for_session(fs(), record.to_owned(), SESSION)).limit(LIMIT),
        )
        .expect("the session is remote");
    registry
        .remote(
            "worker",
            Remote::new(GrpcReports::for_session(fs(), record.to_owned(), SESSION)).limit(LIMIT),
        )
        .expect("the worker is remote");
    for name in session_views::NAMES {
        registry
            .described_projector(
                ComponentDescriptor {
                    name: name.to_owned(),
                    program_version: "test-1".to_owned(),
                    kind: Some(component_descriptor::Kind::Projector(ProjectorDescriptor {
                        input_aggregates: vec!["run".to_owned()],
                    })),
                },
                GrpcProjector::for_session(fs(), record.to_owned(), SESSION, name),
            )
            .expect("the projector");
    }
    let app = Arc::new(
        // As the runner has it: the run's events are stamped by the clock that the home's deadlines are read from, not the machine's.
        App::builder(
            Arc::clone(&store),
            registry,
            run_app::Stamped::new(Arc::new(
                worker_test_support::SharedClock::open(dir.path()).expect("the clock"),
            )),
        )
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
    clock: worker_test_support::SharedClock,
}

async fn rig(name: &str) -> Rig {
    rig_with(name, Fake::boxed(), true).await
}

async fn rig_with(name: &str, making: Arc<dyn Making>, attaches: bool) -> Rig {
    let dir = TestDir::new(name);
    let (file, doors) = (
        dir.path().join("sessions.db"),
        dir.path().join("session-doors"),
    );
    let home = dir.path().to_owned();
    let clock_home = home.clone();
    let settings: Arc<dyn Fn() -> NewCoreSettings> = Arc::new(move || {
        let next = std::sync::atomic::AtomicU8::new(1);
        NewCoreSettings {
            file: file.clone(),
            doors: doors.clone(),
            fs: fs(),
            entropy: Arc::new(move || {
                Ok([next.fetch_add(1, std::sync::atomic::Ordering::SeqCst); 32])
            }),
            making: Arc::clone(&making),
            held_retry: held(),
            files: Arc::new(worker_app::NoFiles),
            moments: Arc::new(
                worker_test_support::TestMoments::open(&clock_home).expect("moments"),
            ),
            clock: Arc::new(worker_test_support::SharedClock::open(&clock_home).expect("a clock")),
            runner_wait: CONNECT_WAIT,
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
    let attached = if attaches {
        attach(&asks, &routes)
    } else {
        tokio::spawn(async {})
    };
    Rig {
        dir,
        core,
        runner,
        attached,
        asks,
        routes,
        opened,
        settings,
        clock: worker_test_support::SharedClock::open(&home).expect("the clock"),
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
            .from_conversation(false)
            .from_start(vec![])
            .by_hooks(vec![])
            .gone(vec![])
            .send_with(angzarr_embedded::SendOptions::new("prepared").within(LIMIT))
            .await
            .expect("prepared");
        client()
            .record_agent_started(root())
            .conversation("conv-1".to_owned())
            .pid(1)
            .process_started(String::new())
            .container(String::new())
            .empty(false)
            .send_with(angzarr_embedded::SendOptions::new("started").within(LIMIT))
            .await
            .expect("started");
    }

    /// The daemon ends and is started again on the same file and the same records, and the runner attaches to it again.
    async fn restart(self) -> Rig {
        self.restart_after(Duration::ZERO).await
    }

    /// As [`Rig::restart`], with the clock moved while the daemon is away.
    async fn restart_after(mut self, away: Duration) -> Rig {
        self.core.shutdown(Duration::ZERO).await;
        if !away.is_zero() {
            self.clock.advance(away).expect("the clock moves");
        }
        self.core = NewCore::start((self.settings)())
            .await
            .expect("started again");
        self.attached.abort();
        self.attached = attach(&self.asks, &self.routes);
        self
    }

    /// Both applications have done what they can: what waits for a runner that is not there is never quiet, so this is a moment.
    async fn settle(&self) {
        let _ = tokio::time::timeout(Duration::from_secs(2), self.quiet()).await;
    }

    /// The clock moves, once the alarm clock waits for the next alarm; and what falls due is done.
    async fn pass(&self, by: Duration) {
        let clock = self.clock.clone();
        tokio::task::spawn_blocking(move || {
            clock.wait_for_sleepers(1).expect("the alarm clock waits");
            clock.advance(by).expect("the clock moves");
        })
        .await
        .expect("moved");
        self.settle().await;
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
async fn what_the_new_core_records_is_stamped_by_the_clock_that_ctxloom_reads() {
    // The test home's clock stands in 2027, not at the machine's day: the one clock is the one that stamps, and that alarms wait on.
    let rig = rig("stamped").await;
    rig.settle().await;
    let cover = Cover {
        aggregate: "session".to_owned(),
        root: Some(Uuid::from_bytes(worker_rules::session_root(SESSION))),
        edition: None,
    };
    let pages = rig.core.app().events(&cover).await.expect("the events");
    assert!(!pages.is_empty());
    let clock = worker_ports::Clock::now(&rig.clock).since_epoch().as_secs();
    for page in &pages {
        let at = page
            .meta
            .as_ref()
            .and_then(|m| m.recorded_at.as_ref())
            .expect("a time")
            .seconds as u64;
        assert!(
            at.abs_diff(clock) < 60,
            "{at} is not near the clock's {clock}"
        );
    }
    rig.end().await;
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
async fn the_transcript_of_a_one_off_session_is_found_by_the_name_of_its_session_or_of_its_run() {
    let rig = rig("flow-transcript-door").await;
    rig.quiet().await;
    rig.script_turn().await;
    let root = || RunRoot::of(Uuid::from_bytes(worker_rules::run_root(RUN)));
    RunClient::new(Arc::clone(&rig.runner))
        .record_turn_started(root())
        .took(vec![SESSION.to_owned()])
        .typed(String::new())
        .prompt(String::new())
        .joins(false)
        .send_with(angzarr_embedded::SendOptions::new("turn-started").within(LIMIT))
        .await
        .expect("started");
    RunClient::new(Arc::clone(&rig.runner))
        .record_turn_ended(root())
        .how(words_v2::domain::TurnHow::Completed)
        .text("the tests pass".to_owned())
        .names(Vec::<String>::new())
        .prompt(String::new())
        .during_execution(false)
        .send_with(angzarr_embedded::SendOptions::new("turn-ended").within(LIMIT))
        .await
        .expect("ended");
    rig.quiet().await;
    let keeper = rig.core.keeper();
    for name in [SESSION, RUN] {
        let said = keeper.transcript(name.to_owned()).await.expect("found");
        assert_eq!(said.turns.len(), 1, "{said:?}");
        assert_eq!(said.turns[0].text, "the tests pass");
        assert_eq!(said.turns[0].messages[0].text, "check the tests");
    }
    let none = keeper
        .transcript("nobody".to_owned())
        .await
        .expect_err("none");
    assert!(matches!(
        none,
        worker_ports::PersonFailure::Refused(worker_ports::Refusal::NoSuchWorker { .. })
    ));
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_stop_counts_the_runs_of_the_new_core_and_with_agents_ends_them_through_the_session(
) {
    let rig = rig("flow-daemon-stop").await;
    rig.quiet().await;
    rig.script_turn().await;
    let keeper = rig.core.keeper();
    // Without the agents: counted, and nothing is asked of them.
    let counted = keeper
        .stop_all(CallId::from("stop-0"), false)
        .await
        .expect("counted");
    assert_eq!((counted.ended, counted.running), (0, 1));
    assert!(!rig
        .runner_events()
        .await
        .iter()
        .any(|e| matches!(e, RunEvent::StopAsked(_))));
    // With them: the session is told to stop, the run is stopped through it, and its end is counted.
    let (stopped, ()) = tokio::join!(keeper.stop_all(CallId::from("stop-1"), true), async {
        loop {
            if rig
                .runner_events()
                .await
                .iter()
                .any(|e| matches!(e, RunEvent::StopAsked(_)))
            {
                break;
            }
            tokio::task::yield_now().await;
        }
        RunClient::new(Arc::clone(&rig.runner))
            .record_run_ended(RunRoot::of(Uuid::from_bytes(worker_rules::run_root(RUN))))
            .how(Ending::Stopped)
            .code(0)
            .signal(0)
            .goes_on_as(String::new())
            .reason(String::new())
            .differs(vec![])
            .conversation(String::new())
            .run(RUN.to_owned())
            .send_with(angzarr_embedded::SendOptions::new("ended-by-stop").within(LIMIT))
            .await
            .expect("ended");
    });
    let stopped = stopped.expect("stopped");
    assert_eq!((stopped.ended, stopped.running), (1, 0));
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
        .reason(String::new())
        .differs(vec![])
        .conversation(String::new())
        .run(RUN.to_owned())
        .send_with(angzarr_embedded::SendOptions::new("ended").within(LIMIT))
        .await
        .expect("ended");
    // The key of the run that ended is taken back with its end: what the runner has still to tell is refused from then on, and is
    // never quiet (see the report); a moment is waited for.
    rig.settle().await;
    let events = rig.session_events().await;
    let has = |f: fn(&SessionEvent) -> bool| events.iter().filter(|e| f(e)).count();
    assert_eq!(has(|e| matches!(e, SessionEvent::StartMade(_))), 1);
    assert_eq!(has(|e| matches!(e, SessionEvent::RunStarted(_))), 1);
    assert_eq!(has(|e| matches!(e, SessionEvent::RunEnded(_))), 1);
    assert_eq!(has(|e| matches!(e, SessionEvent::SessionEnded(_))), 1);
    let listed = rig.core.views().list().await.expect("the list");
    assert_eq!(listed[0].state, "ended");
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
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([9; 16])).within(LIMIT))
        .await
        .expect("stopped");
    rig.quiet().await;
    let events = rig.runner_events().await;
    assert_eq!(count(&events, |e| matches!(e, RunEvent::StopAsked(_))), 1);
    rig.end().await;
}

/// A stop that the session asks while the runner's attachment is cut waits, and reaches the run once the runner has attached again: nothing
/// of ours wakes it, angzarr tries it again on its own pauses.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_that_the_session_asks_while_the_runner_is_cut_reaches_the_run_when_it_attaches_again(
) {
    let mut rig = rig("flow-stops-cut").await;
    rig.quiet().await;
    rig.attached.abort();
    let _ = (&mut rig.attached).await;
    SessionClient::new(rig.core.app())
        .stop_session(SessionRoot::of(Uuid::from_bytes(
            worker_rules::session_root(SESSION),
        )))
        .until(angzarr_embedded::Timestamp::constant(60, 0))
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([9; 16])).within(LIMIT))
        .await
        .expect("stopped");
    assert_eq!(
        count(&rig.runner_events().await, |e| matches!(
            e,
            RunEvent::StopAsked(_)
        )),
        0,
        "nothing reached a run that is not attached"
    );
    rig.attached = attach(&rig.asks, &rig.routes);
    let began = std::time::Instant::now();
    loop {
        if count(&rig.runner_events().await, |e| {
            matches!(e, RunEvent::StopAsked(_))
        }) == 1
        {
            break;
        }
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "the stop never came"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    rig.end().await;
}

/// The runner attaches anew while its first attachment stands, and a stop comes at once: the second replaces the first, and the stop reaches
/// the run by it.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_that_comes_as_the_runner_attaches_anew_reaches_the_run() {
    let mut rig = rig("flow-stops-renewed").await;
    rig.quiet().await;
    let first = std::mem::replace(&mut rig.attached, attach(&rig.asks, &rig.routes));
    SessionClient::new(rig.core.app())
        .stop_session(SessionRoot::of(Uuid::from_bytes(
            worker_rules::session_root(SESSION),
        )))
        .until(angzarr_embedded::Timestamp::constant(60, 0))
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([9; 16])).within(LIMIT))
        .await
        .expect("stopped");
    let began = std::time::Instant::now();
    loop {
        if count(&rig.runner_events().await, |e| {
            matches!(e, RunEvent::StopAsked(_))
        }) == 1
        {
            break;
        }
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "the stop never came"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    first.abort();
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
        .prompt(String::new())
        .joins(false)
        .send_with(angzarr_embedded::SendOptions::new("turn-started").within(LIMIT))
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
        .names(Vec::<String>::new())
        .prompt(String::new())
        .during_execution(false)
        .send_with(angzarr_embedded::SendOptions::new("turn-ended").within(LIMIT))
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
    // A one-off request has no worker: what its turn answered is crossed off nowhere, and the session holds no message.
    rig.end().await;
}

/// The agent of the run asks to run a tool: what the runner's door records for it.
async fn ask(rig: &Rig, call: &str) {
    let root = RunRoot::of(Uuid::from_bytes(worker_rules::run_root(RUN)));
    let now = worker_ports::Clock::now(&rig.clock).since_epoch();
    let at = |plus: u64| angzarr_embedded::Timestamp::constant((now.as_secs() + plus) as i64, 0);
    RunClient::new(Arc::clone(&rig.runner))
        .ask_permission(root)
        .call(call.to_owned())
        .tool("Bash".to_owned())
        .input(r#"{"command":"touch hi.txt"}"#.to_owned())
        .options(vec!["allow once".to_owned(), "deny".to_owned()])
        .when(at(0))
        .until(at(300))
        .send_with(
            angzarr_embedded::SendOptions::new(Uuid::from_bytes(worker_rules::call_command(
                call, "ask",
            )))
            .within(LIMIT),
        )
        .await
        .expect("asked");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_ask_of_a_run_is_in_the_inbox_and_the_person_answers_it_from_there() {
    let rig = rig("inbox-answered").await;
    rig.quiet().await;
    rig.script_turn().await;
    ask(&rig, "ask-1").await;
    // A repeated call of the agent is the same ask.
    ask(&rig, "ask-1").await;
    rig.quiet().await;
    let keeper = rig.core.keeper();
    let listed = keeper.list_inbox(false).await.expect("the inbox");
    assert_eq!(listed.len(), 1, "{listed:?}");
    let entry = &listed[0];
    assert_eq!(entry.what, "Bash: touch hi.txt");
    assert_eq!(entry.kind, worker_ports::EntryKind::Permission);
    assert_eq!(entry.how, None);
    let shown = keeper.show_entry(entry.name.clone()).await.expect("shown");
    assert_eq!(shown.options, ["allow once", "deny"]);
    // An answer that is none of the options is refused, and nothing is recorded.
    let refused = keeper
        .answer_entry(CallId::from("answer-0"), entry.name.clone(), "maybe".into())
        .await
        .expect_err("not an option");
    assert!(matches!(
        refused,
        worker_ports::PersonFailure::Refused(worker_ports::Refusal::NotAnOption { .. })
    ));
    let done = keeper
        .answer_entry(
            CallId::from("answer-1"),
            entry.name.clone(),
            "allow once".into(),
        )
        .await
        .expect("answered");
    assert_eq!((done.waits, done.late), (false, false));
    let ended = rig
        .runner_events()
        .await
        .into_iter()
        .filter(|e| matches!(e, RunEvent::AskEnded(a) if a.how == run_v2::domain::AskHow::Answered && a.option == "allow once"))
        .count();
    assert_eq!(ended, 1, "the run recorded the answer once");
    rig.quiet().await;
    assert!(keeper.list_inbox(false).await.expect("open").is_empty());
    let all = keeper.list_inbox(true).await.expect("all");
    assert_eq!(all[0].how.as_deref(), Some("answered"));
    // A second answer, by the same call or another, finds the entry ended and is told how: it changes nothing.
    for call in ["answer-1", "answer-2"] {
        let again = keeper
            .answer_entry(CallId::from(call), entry.name.clone(), "deny".into())
            .await
            .expect_err("it has ended");
        assert!(matches!(
            again,
            worker_ports::PersonFailure::Refused(worker_ports::Refusal::EntryEnded { ref how, .. }) if how == "answered"
        ));
    }
    let late = keeper
        .answer_entry(CallId::from("answer-3"), entry.name.clone(), "deny".into())
        .await
        .expect_err("it has ended");
    assert!(matches!(
        late,
        worker_ports::PersonFailure::Refused(worker_ports::Refusal::EntryEnded { ref how, .. }) if how == "answered"
    ));
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_is_not_an_entry_of_the_new_core_is_no_such_entry_and_an_ask_that_the_run_declined_meanwhile_says_so(
) {
    let rig = rig("inbox-late").await;
    rig.quiet().await;
    rig.script_turn().await;
    ask(&rig, "ask-1").await;
    rig.quiet().await;
    let keeper = rig.core.keeper();
    let none = keeper
        .show_entry("calm-amber-otter".into())
        .await
        .expect_err("none");
    assert!(matches!(
        none,
        worker_ports::PersonFailure::Refused(worker_ports::Refusal::NoSuchEntry { .. })
    ));
    let name = keeper.list_inbox(false).await.expect("inbox")[0]
        .name
        .clone();
    // The run declines the ask in its time; the projection has not told the daemon yet when the person answers.
    RunClient::new(Arc::clone(&rig.runner))
        .record_ask_overdue(RunRoot::of(Uuid::from_bytes(worker_rules::run_root(RUN))))
        .call("ask-1".to_owned())
        .send_with(angzarr_embedded::SendOptions::new("overdue").within(LIMIT))
        .await
        .expect("overdue");
    let told = keeper
        .answer_entry(CallId::from("answer-1"), name, "allow once".into())
        .await;
    // Told that it came too late: either by what the entry says already, or by the run, which recorded nothing.
    match told {
        Ok(done) => assert!(done.late, "{done:?}"),
        Err(worker_ports::PersonFailure::Refused(worker_ports::Refusal::EntryEnded {
            how,
            ..
        })) => {
            assert_eq!(how, "declined");
        }
        Err(other) => panic!("{other:?}"),
    }
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_cannot_be_reached_is_told_to_the_person_and_nothing_is_kept() {
    let rig = rig_with("inbox-away", Fake::boxed(), true).await;
    rig.quiet().await;
    rig.script_turn().await;
    ask(&rig, "ask-1").await;
    rig.quiet().await;
    let keeper = rig.core.keeper();
    let name = keeper.list_inbox(false).await.expect("inbox")[0]
        .name
        .clone();
    // The runner goes away: its connection is cut.
    rig.attached.abort();
    rig.quiet().await;
    let told = tokio::time::timeout(
        Duration::from_secs(20),
        keeper.answer_entry(CallId::from("answer-1"), name.clone(), "allow once".into()),
    )
    .await
    .expect("the person is not kept waiting");
    assert!(
        matches!(told, Err(worker_ports::PersonFailure::Unavailable(_))),
        "{told:?}"
    );
    assert_eq!(
        keeper.list_inbox(false).await.expect("inbox").len(),
        1,
        "the entry is open still"
    );
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
#[expect(
    clippy::disallowed_methods,
    reason = "a test makes the directory of its own records read-only"
)]
async fn a_core_that_fails_between_its_application_and_its_serving_stops_the_application_and_the_next_start_finds_nothing_undone(
) {
    use std::os::unix::fs::PermissionsExt as _;
    let rig = rig("fails-open").await;
    rig.quiet().await;
    let Rig {
        dir,
        core,
        runner,
        attached,
        settings,
        ..
    } = rig;
    let doors = dir.path().join("session-doors");
    core.shutdown(Duration::ZERO).await;
    // The record of the run that lives cannot be written again with the address of the door that is new: the start fails.
    std::fs::set_permissions(&doors, std::fs::Permissions::from_mode(0o500)).expect("read only");
    let failed = NewCore::start(settings()).await;
    std::fs::set_permissions(&doors, std::fs::Permissions::from_mode(0o700)).expect("writable");
    assert!(failed.is_err(), "the records cannot be written");
    // The application of the failed start was stopped in order: the same file is taken by the next start at once, and what it holds is whole.
    let core = tokio::time::timeout(Duration::from_secs(20), NewCore::start(settings()))
        .await
        .expect("not held by a start that failed")
        .expect("started again");
    assert_eq!(core.views().list().await.expect("the list").len(), 1);
    core.shutdown(Duration::ZERO).await;
    attached.abort();
    runner.shutdown(Duration::ZERO).await;
    drop(dir);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_is_back_is_told_the_rest_of_the_turn_that_it_missed_by_the_projectors_too() {
    let rig = rig("flow-projected-after").await;
    rig.quiet().await;
    rig.script_turn().await;
    let client = || RunClient::new(Arc::clone(&rig.runner));
    let root = || RunRoot::of(Uuid::from_bytes(worker_rules::run_root(RUN)));
    client()
        .record_turn_started(root())
        .took(vec![SESSION.to_owned()])
        .typed(String::new())
        .prompt(String::new())
        .joins(false)
        .send_with(angzarr_embedded::SendOptions::new("turn-started").within(LIMIT))
        .await
        .expect("started");
    rig.quiet().await;
    let rig = rig.restart_after(Duration::from_secs(600)).await;
    let client = || RunClient::new(Arc::clone(&rig.runner));
    client()
        .record_turn_ended(root())
        .how(words_v2::domain::TurnHow::Completed)
        .text("the tests pass".to_owned())
        .names(Vec::<String>::new())
        .prompt(String::new())
        .during_execution(false)
        .send_with(angzarr_embedded::SendOptions::new("turn-ended").within(LIMIT))
        .await
        .expect("ended");
    tokio::time::timeout(LIMIT, rig.quiet())
        .await
        .expect("all that the run recorded is told to the daemon that is back");
    let said = rig
        .core
        .views()
        .transcript(SESSION)
        .await
        .expect("transcript");
    assert!(said.iter().any(|s| s.text == "the tests pass"), "{said:?}");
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
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([9; 16])).within(LIMIT))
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

// ---- the alarms: what falls due when nobody comes, and what does not count any more

/// What `start-maker` is while it never answers: it waits for the test to let it go.
struct Stuck(
    Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
    std::sync::atomic::AtomicBool,
);

impl Making for Stuck {
    fn admit(&self, wanted: &session::domain::StartWanted) -> Result<Admission, Refused> {
        // The first reading is the person's door judging the role at once; the one that does not come is the start-maker's.
        if !self.1.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Fake.admit(wanted);
        }
        let (lock, wake) = &*self.0;
        let mut let_go = lock.lock().unwrap();
        while !*let_go {
            let_go = wake.wait(let_go).unwrap();
        }
        Fake.admit(wanted)
    }
}

fn has(events: &[SessionEvent], f: fn(&SessionEvent) -> bool) -> usize {
    events.iter().filter(|e| f(e)).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_never_comes_ends_the_run_when_the_time_of_the_start_is_over_and_the_list_says_so(
) {
    let rig = rig_with("alarm-nobody", Fake::boxed(), false).await;
    rig.settle().await;
    // The start was made; nobody attached. Before its time nothing is done.
    assert_eq!(
        has(&rig.session_events().await, |e| matches!(
            e,
            SessionEvent::StartMade(_)
        )),
        1
    );
    assert_eq!(
        has(&rig.session_events().await, |e| matches!(
            e,
            SessionEvent::RunnerEndWanted(_)
        )),
        0
    );
    assert!(
        fs().read(&rig.opened.record).is_ok(),
        "the run's key is in its record"
    );
    rig.pass(Duration::from_secs(130)).await;
    let events = rig.session_events().await;
    assert_eq!(
        has(&events, |e| matches!(e, SessionEvent::RunnerEndWanted(_))),
        1
    );
    assert_eq!(has(&events, |e| matches!(e, SessionEvent::RunEnded(_))), 1);
    assert_eq!(
        has(&events, |e| matches!(e, SessionEvent::SessionEnded(_))),
        1
    );
    // The list shows it though no run began, and the key of the run that ended is taken back with its record.
    let listed = rig.core.views().list().await.expect("the list");
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(
        (listed[0].session.as_str(), listed[0].state.as_str()),
        (SESSION, "ended")
    );
    assert!(
        fs().read(&rig.opened.record).is_err(),
        "the record of the run's door is gone"
    );
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_is_not_made_in_its_time_is_refused_and_the_one_off_session_ends() {
    let gate = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
    let rig = rig_with(
        "alarm-refused",
        Arc::new(Stuck(
            Arc::clone(&gate),
            std::sync::atomic::AtomicBool::new(false),
        )),
        false,
    )
    .await;
    rig.settle().await;
    rig.pass(Duration::from_secs(130)).await;
    let events = rig.session_events().await;
    assert_eq!(
        has(&events, |e| matches!(e, SessionEvent::StartRefused(_))),
        1
    );
    assert_eq!(
        has(&events, |e| matches!(e, SessionEvent::SessionEnded(_))),
        1
    );
    assert_eq!(has(&events, |e| matches!(e, SessionEvent::StartMade(_))), 0);
    let listed = rig.core.views().list().await.expect("the list");
    assert_eq!(listed[0].state, "ended");
    // Let the reading go: its answer comes too late, and records nothing.
    *gate.0.lock().unwrap() = true;
    gate.1.notify_all();
    rig.settle().await;
    assert_eq!(
        has(&rig.session_events().await, |e| matches!(
            e,
            SessionEvent::StartMade(_)
        )),
        0
    );
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_alarm_that_comes_after_the_run_has_begun_changes_nothing() {
    let rig = rig("alarm-late").await;
    rig.quiet().await;
    rig.script_turn().await;
    rig.quiet().await;
    rig.pass(Duration::from_secs(130)).await;
    let events = rig.session_events().await;
    assert_eq!(
        has(&events, |e| matches!(e, SessionEvent::RunnerEndWanted(_))),
        0
    );
    assert_eq!(has(&events, |e| matches!(e, SessionEvent::RunEnded(_))), 0);
    assert_eq!(
        has(&events, |e| matches!(e, SessionEvent::SessionEnded(_))),
        0
    );
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_whose_time_fell_due_while_the_daemon_was_away_begins_its_time_anew_and_is_given_up_only_when_that_is_over(
) {
    let rig = rig_with("alarm-away", Fake::boxed(), false).await;
    rig.settle().await;
    // The daemon is away while the time passes, and no runner is alive.
    let rig = rig.restart_after(Duration::from_secs(130)).await;
    rig.settle().await;
    let ended = |events: &[SessionEvent]| has(events, |e| matches!(e, SessionEvent::RunEnded(_)));
    let again = |events: &[SessionEvent]| {
        has(
            events,
            |e| matches!(e, SessionEvent::StartMade(m) if m.again),
        )
    };
    let events = rig.session_events().await;
    assert_eq!(ended(&events), 0, "the runners have their short time first");
    assert_eq!(again(&events), 0);
    rig.pass(CONNECT_WAIT).await;
    // The alarm comes late: it is no evidence, and the time of the start begins anew, with only the later end.
    let events = rig.until_again(1).await;
    assert_eq!(again(&events), 1, "the time begins anew");
    assert_eq!(ended(&events), 0);
    assert_eq!(
        has(&events, |e| matches!(e, SessionEvent::RunnerEndWanted(_))),
        0
    );
    assert_eq!(
        has(&events, |e| matches!(e, SessionEvent::StartMade(_))),
        2,
        "the start, and once more"
    );
    rig.pass(Duration::from_secs(119)).await;
    assert_eq!(
        ended(&rig.session_events().await),
        0,
        "not before the new end"
    );
    rig.pass(Duration::from_secs(1)).await;
    // The new time is over, and on time: the list says when the session has ended.
    tokio::time::timeout(
        LIMIT,
        rig.core
            .views()
            .until(|rows| rows.iter().any(|r| r.state == "ended")),
    )
    .await
    .expect("the session ends")
    .expect("the list");
    let events = rig.session_events().await;
    assert_eq!(ended(&events), 1);
    assert_eq!(
        has(&events, |e| matches!(e, SessionEvent::SessionEnded(_))),
        1
    );
    rig.end().await;
}

fn again_count(events: &[SessionEvent]) -> usize {
    has(
        events,
        |e| matches!(e, SessionEvent::StartMade(m) if m.again),
    )
}

impl Rig {
    /// The session's events once the time of the start has begun anew `n` times: what the late alarm records is done when the clock's
    /// sleeper has woken, and that is not when `pass` returns.
    async fn until_again(&self, n: usize) -> Vec<SessionEvent> {
        tokio::time::timeout(LIMIT, async {
            loop {
                let events = self.session_events().await;
                if again_count(&events) >= n {
                    return events;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the time of the start began anew")
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_report_that_comes_after_the_start_was_made_once_more_ends_the_wait_and_the_new_end_finds_nothing(
) {
    let rig = rig("alarm-after-again").await;
    rig.quiet().await;
    let rig = rig.restart_after(Duration::from_secs(600)).await;
    rig.settle().await;
    rig.pass(CONNECT_WAIT).await;
    rig.until_again(1).await;
    // The runner's report comes now, before the new end.
    rig.script_turn().await;
    rig.settle().await;
    rig.pass(Duration::from_secs(200)).await;
    let events = rig.session_events().await;
    assert_eq!(
        has(&events, |e| matches!(e, SessionEvent::RunStarted(_))),
        1
    );
    assert_eq!(
        has(&events, |e| matches!(e, SessionEvent::RunnerEndWanted(_))),
        0
    );
    assert_eq!(has(&events, |e| matches!(e, SessionEvent::RunEnded(_))), 0);
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_killed_again_before_the_new_end_and_back_after_it_begins_the_time_anew_once_more()
{
    let rig = rig("alarm-killed-again").await;
    rig.quiet().await;
    let rig = rig.restart_after(Duration::from_secs(600)).await;
    rig.settle().await;
    rig.pass(CONNECT_WAIT).await;
    rig.until_again(1).await;
    // Killed again; back after the new end: the alarm is late once more, and no end is asked.
    let rig = rig.restart_after(Duration::from_secs(600)).await;
    rig.settle().await;
    rig.pass(CONNECT_WAIT).await;
    let events = rig.until_again(2).await;
    assert_eq!(
        has(&events, |e| matches!(e, SessionEvent::RunnerEndWanted(_))),
        0
    );
    rig.script_turn().await;
    rig.settle().await;
    let events = rig.session_events().await;
    assert_eq!(
        has(&events, |e| matches!(e, SessionEvent::RunStarted(_))),
        1
    );
    assert_eq!(has(&events, |e| matches!(e, SessionEvent::RunEnded(_))), 0);
    rig.end().await;
}

/// A stop that the run ignores falls overdue while no daemon runs: the next daemon gives the runner its short time to say how it stands,
/// then ends it by force, once.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_that_falls_overdue_while_the_daemon_is_away_is_ended_by_force_once_after_the_short_time(
) {
    let rig = rig("alarm-stop-away").await;
    rig.quiet().await;
    rig.script_turn().await;
    rig.quiet().await;
    let now = rig.clock.advance(Duration::ZERO).expect("the time");
    let until = angzarr_embedded::Timestamp::constant(
        i64::try_from(now.since_epoch().as_secs()).expect("seconds") + 10,
        0,
    );
    SessionClient::new(rig.core.app())
        .stop_session(SessionRoot::of(Uuid::from_bytes(
            worker_rules::session_root(SESSION),
        )))
        .until(until)
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([9; 16])).within(LIMIT))
        .await
        .expect("stopped");
    rig.quiet().await;
    // The run ignores the stop; before its time, nothing is forced.
    let ends =
        |events: &[SessionEvent]| has(events, |e| matches!(e, SessionEvent::RunnerEndWanted(_)));
    assert_eq!(ends(&rig.session_events().await), 0);
    // The daemon is away while the time of the stop passes.
    let rig = rig.restart_after(Duration::from_secs(60)).await;
    rig.settle().await;
    assert_eq!(
        ends(&rig.session_events().await),
        0,
        "the runner has its short time first"
    );
    rig.pass(CONNECT_WAIT).await;
    tokio::time::timeout(LIMIT, async {
        while ends(&rig.session_events().await) == 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the end by force is asked");
    rig.settle().await;
    let events = rig.session_events().await;
    assert_eq!(ends(&events), 1, "once");
    assert_eq!(has(&events, |e| matches!(e, SessionEvent::StopAsked(_))), 1);
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_is_away_longer_than_the_time_of_a_start_finds_its_runner_alive_and_ends_nothing(
) {
    let rig = rig("alarm-alive").await;
    rig.quiet().await;
    // The daemon is away past the time of the start; its runner lives and tells the agent started when the daemon is back.
    let rig = rig.restart_after(Duration::from_secs(600)).await;
    rig.script_turn().await;
    rig.settle().await;
    rig.pass(CONNECT_WAIT).await;
    let events = rig.session_events().await;
    assert_eq!(
        has(&events, |e| matches!(e, SessionEvent::RunStarted(_))),
        1
    );
    assert_eq!(has(&events, |e| matches!(e, SessionEvent::RunEnded(_))), 0);
    assert_eq!(
        has(&events, |e| matches!(e, SessionEvent::SessionEnded(_))),
        0
    );
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_to_a_run_that_ended_is_answered_as_over_also_after_the_daemon_is_started_again()
{
    let rig = rig_with("alarm-over", Fake::boxed(), false).await;
    rig.settle().await;
    rig.pass(Duration::from_secs(130)).await;
    let rig = rig.restart().await;
    // Nobody is attached and the key is gone: the command is not held for a runner that will never answer.
    let answered = tokio::time::timeout(
        Duration::from_secs(5),
        RunClient::new(rig.core.app())
            .stop_run(RunRoot::of(Uuid::from_bytes(worker_rules::run_root(RUN))))
            .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([7; 16])).within(LIMIT)),
    )
    .await
    .expect("answered at once, not held")
    .expect("accepted");
    assert!(answered.accepted().is_some());
    rig.end().await;
}

/// A role in a container that is refused when it is judged leaves nothing: no session, no key, no door.
struct NoContainerHere;

impl Making for NoContainerHere {
    fn admit(&self, _: &session::domain::StartWanted) -> Result<Admission, Refused> {
        Err(Refused::Role {
            detail: "no-container\u{1f}developer".into(),
            roles: Vec::new(),
        })
    }
}

#[tokio::test]
async fn a_one_off_request_in_a_container_that_is_refused_when_judged_leaves_no_session_and_no_key()
{
    let dir = TestDir::new("new-core-no-container");
    let home = dir.path().to_owned();
    let doors = dir.path().join("session-doors");
    let core = NewCore::start(NewCoreSettings {
        file: dir.path().join("sessions.db"),
        doors: doors.clone(),
        fs: fs(),
        entropy: Arc::new(|| Ok([1; 32])),
        making: Arc::new(NoContainerHere),
        held_retry: held(),
        files: Arc::new(worker_app::NoFiles),
        moments: Arc::new(worker_test_support::TestMoments::open(&home).expect("moments")),
        clock: Arc::new(worker_test_support::SharedClock::open(&home).expect("a clock")),
        runner_wait: CONNECT_WAIT,
    })
    .await
    .expect("the new core");
    let refused = core
        .keeper()
        .open_session(
            CallId::from("call-9"),
            OpenSession {
                role: "developer".into(),
                directory: "/work".into(),
                text: "go".into(),
                degraded: false,
            },
        )
        .await
        .expect_err("refused");
    assert!(
        matches!(&refused, worker_ports::SessionRefusal::Refused { code, .. } if code == "no-container"),
        "{refused:?}"
    );
    let made = fs().read_dir(&doors).map_or(0, |entries| entries.len());
    assert_eq!(made, 0, "a key or a door was made");
}

// ---- what the one mailbox relies on: a run that is over answers, and its reports keep their order

/// A command to a run that is over is refused, and a fact to it records nothing and is not refused: the way that a policy's sends take.
#[tokio::test(flavor = "multi_thread")]
async fn a_post_to_a_run_that_is_over_is_refused_and_a_fact_to_it_records_nothing() {
    let rig = rig("flow-over-answers").await;
    rig.quiet().await;
    rig.script_turn().await;
    RunClient::new(Arc::clone(&rig.runner))
        .record_run_ended(RunRoot::of(Uuid::from_bytes(worker_rules::run_root(RUN))))
        .how(Ending::Exited)
        .code(0)
        .signal(0)
        .goes_on_as(String::new())
        .reason(String::new())
        .differs(vec![])
        .conversation(String::new())
        .run(RUN.to_owned())
        .send_with(angzarr_embedded::SendOptions::new("ended").within(LIMIT))
        .await
        .expect("ended");
    rig.settle().await;
    let before = rig.runner_events().await.len();
    let root = || RunRoot::of(Uuid::from_bytes(worker_rules::run_root(RUN)));
    // The runner is still attached: the run itself refuses. Then it is gone: the daemon says that the run is over.
    for (id, attached) in [(5, true), (6, false)] {
        if !attached {
            rig.attached.abort();
            rig.settle().await;
        }
        let posted = RunClient::new(rig.core.app())
            .post_message(root())
            .items(vec![words_v2::domain::Item {
                id: "m1".into(),
                text: "now the docs".into(),
                urgency: words_v2::domain::Urgency::Wake,
                guidance: false,
                place: 0,
                from: "boss".into(),
                accepted: angzarr_embedded::Timestamp::UNIX_EPOCH,
                passed_before: false,
            }])
            .run(RUN.to_owned())
            .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([id; 16])).within(LIMIT))
            .await
            .expect("answered");
        assert!(
            posted.refused().is_some() && posted.accepted().is_none(),
            "a command to a run that is over comes back as a refusal"
        );
    }
    let told = RunClient::new(rig.core.app())
        .record_ask_answered(root())
        .call("c1".to_owned())
        .option("yes".to_owned())
        .who(run_v2::domain::Who::User)
        .send_with(angzarr_embedded::SendOptions::new("fact-1").within(LIMIT))
        .await
        .expect("answered");
    assert!(
        told.events().expect("answered with its events").is_empty(),
        "a fact to a run that is over is not refused, and records nothing"
    );
    assert_eq!(rig.runner_events().await.len(), before);
    rig.end().await;
}

/// What a run reports reaches the daemon in the order of the run's stream, also when the daemon is away for some of it and for the
/// moment between.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_run_reports_reaches_the_daemon_in_the_order_of_its_stream_over_a_daemon_that_was_away(
) {
    let mut rig = rig("flow-report-order").await;
    rig.quiet().await;
    rig.script_turn().await;
    let root = || RunRoot::of(Uuid::from_bytes(worker_rules::run_root(RUN)));
    let runner = Arc::clone(&rig.runner);
    let choose = |model: &'static str| {
        let (runner, id) = (Arc::clone(&runner), model);
        async move {
            RunClient::new(runner)
                .record_model_chosen(root())
                .model(model.to_owned())
                .effort(String::new())
                .send_with(angzarr_embedded::SendOptions::new(id).within(LIMIT))
                .await
                .expect("chosen");
        }
    };
    choose("m1").await;
    rig.quiet().await;
    rig.core.shutdown(Duration::ZERO).await;
    choose("m2").await;
    choose("m3").await;
    choose("m4").await;
    rig.core = NewCore::start((rig.settings)())
        .await
        .expect("started again");
    rig.attached.abort();
    rig.attached = attach(&rig.asks, &rig.routes);
    choose("m5").await;
    tokio::time::timeout(LIMIT, rig.quiet())
        .await
        .expect("all that the run recorded is told");
    let models: Vec<String> = rig
        .session_events()
        .await
        .into_iter()
        .filter_map(|e| match e {
            SessionEvent::ModelChosen(m) => Some(m.model),
            _ => None,
        })
        .collect();
    assert_eq!(models, ["m1", "m2", "m3", "m4", "m5"]);
    rig.end().await;
}
