//! The runner of a one-off request on `run-v2`, over the real connection with the stand-in agent: from a start that was made, recorded
//! by the test as the daemon's `start-maker` does, to the end of the session. The daemon's side is the new core's own application
//! (`session`, its policies, the runners' door behind its gate); the runner is `serve`, in this process, with a test home that
//! names its clock and its stand-in agent. Nothing waits for the clock: an ask's time is the shared clock of the test home.
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::too_many_lines,
    reason = "test code: its stores, directories and processes are the test's own"
)]

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use angzarr_coordinator::{Exposure, Reach};
use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Payload as _, Registry, Remote, Spawn, Time, Timestamp};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_embedded_serve::{edge, reads, ServedApp};
use angzarr_store_sqlite::{connect, SqliteStore};
use file_system::Fs;
use next_acceptance::agent_handle::AgentHandle;
use process_env::EnvSnapshot;
use run_v2::domain::{RunClient, RunRoot};
use runner_door::{angzarr_services, open_with, Attached, RunDoorKeys, SessionGate, ToRuns};
use runner_wire::{DaemonAnswers, Refusal, Who};
use serde_json::json;
use session::default_session::DefaultSession;
use session::domain::{OpensAs, SessionClient, SessionEvent, SessionRoot};
use test_dir::TestDir;
use words_v2::domain::{
    Ending, Kind, Launch, Message, Opening, Place, Setup, StartWhy, TurnHow, Urgency, Waits,
};
use worker_host::Places;
use worker_ports::WorkerName;
use worker_test_support::{SharedClock, TEST_HOME_VARIABLE};

use super::{serve, Done, Host, Params};
use crate::seams::Seams;

const LIMIT: Duration = Duration::from_secs(10);
const SESSION: &str = "call-1";
const RUN: &str = "call-1.1";
const TEXT: &str = "check the tests";

type Shop = App<Arc<SqliteStore>>;

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), std::path::Path::new("/")).expect("a file system"))
}

/// The stand-in agent's program, beside the test's own in the target directory.
fn stand_in_exe() -> std::path::PathBuf {
    let test = std::env::current_exe().expect("this test's own path");
    let target = test
        .parent()
        .and_then(std::path::Path::parent)
        .expect("the target directory");
    let exe = target.join("stand-in-agent");
    assert!(
        exe.exists(),
        "no stand-in agent at {}: build the workspace first",
        exe.display()
    );
    exe
}

/// The daemon as far as this test goes: it answers no question of a runner.
struct Silent;

macro_rules! unanswered {
    ($($name:ident($($arg:ty),*) -> $out:ty;)*) => {
        $(fn $name(&self, _: Who $(, _: $arg)*) -> futures::future::BoxFuture<'_, Result<$out, Refusal>> {
            unreachable!()
        })*
    };
}

impl DaemonAnswers for Silent {
    fn what_to_start(
        &self,
        _: Who,
        _: runner_wire::wire::WhatToStart,
    ) -> futures::future::BoxFuture<'_, Result<runner_wire::ToStart, Refusal>> {
        unreachable!()
    }
    unanswered! {
        open_child(runner_wire::wire::OpenChild) -> runner_wire::wire::ChildOpened;
        send_message(runner_wire::wire::SendMessage) -> runner_wire::wire::Sent;
        stop_child(runner_wire::wire::StopChild) -> runner_wire::wire::ChildStopped;
        clear_child(runner_wire::wire::ClearChild) -> runner_wire::wire::ChildCleared;
        close_child(runner_wire::wire::CloseChild) -> runner_wire::wire::ChildClosed;
        list_workers() -> runner_wire::wire::Workers;
    }
}

struct Rig {
    dir: TestDir,
    places: Places,
    env: EnvSnapshot,
    seams: Seams,
    clock: SharedClock,
    app: Arc<Shop>,
    door: runner_door::RunnersDoor,
    keys: Arc<RunDoorKeys>,
}

fn session_root() -> SessionRoot {
    SessionRoot::of(Uuid::from_bytes(worker_rules::session_root(SESSION)))
}

fn id(n: u8) -> Uuid {
    Uuid::from_bytes([n; 16])
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::constant(seconds, 0)
}

fn opening(directory: &str) -> Opening {
    Opening {
        name: SESSION.to_owned(),
        worker: String::new(),
        kind: Kind::OneOff,
        role: "default".to_owned(),
        orchestrator: String::new(),
        orchestrator_in_container: false,
        project: directory.to_owned(),
        directory: directory.to_owned(),
        own_directory: true,
        branch: String::new(),
    }
}

impl Rig {
    async fn new(name: &str) -> Rig {
        let dir = TestDir::new(name);
        let data = dir.path().join("data");
        let home = dir.path().join("test-home");
        std::fs::create_dir_all(dir.path().join("work")).expect("a work directory");
        let places = Places::at(&data).expect("the data directory");
        let clock = SharedClock::open(&home).expect("the test clock");
        let mut seams = Seams::real();
        seams.clock = Arc::new(clock.clone());
        seams.agent_env = std::collections::BTreeMap::from([(
            TEST_HOME_VARIABLE.to_owned(),
            home.display().to_string(),
        )]);
        let env = EnvSnapshot::of([
            ("PATH", "/usr/bin:/bin".to_owned()),
            ("HOME", dir.path().display().to_string()),
        ]);
        let next = Arc::new(AtomicU32::new(1));
        let keys = Arc::new(RunDoorKeys::new(
            fs(),
            places.runner_doors_dir(),
            Arc::new(move || Ok([u8::try_from(next.fetch_add(1, Ordering::SeqCst)).unwrap(); 32])),
            1,
        ));
        // As the daemon does: the way to the runs is made over the runners that attach, before the door that they attach to.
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
        let store = Arc::new(SqliteStore::over(
            connect::to_write(&dir.path().join("daemon.db"), &connect::Settings::default())
                .await
                .expect("a store"),
        ));
        let app = Arc::new(
            App::builder(Arc::clone(&store), registry, TokioTime::new())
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
            reads(Arc::clone(&store), app.exposure().clone(), &app),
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
        Rig {
            dir,
            places,
            env,
            seams,
            clock,
            app,
            door,
            keys,
        }
    }

    fn params(&self) -> Params {
        Params::new(
            RUN,
            SESSION,
            self.places.run_door(RUN),
            self.dir.path().join("work"),
        )
    }

    fn host(&self) -> Host<'_> {
        Host {
            env: &self.env,
            fs: fs(),
            places: &self.places,
            seams: &self.seams,
            agent_env: crate::runner::agent_env(&self.seams, &WorkerName::from(SESSION)),
        }
    }

    fn agent(&self) -> AgentHandle {
        AgentHandle::new(&self.dir.path().join("test-home"), SESSION)
    }

    fn client(&self) -> SessionClient {
        SessionClient::new(Arc::clone(&self.app))
    }

    async fn events(&self) -> Vec<SessionEvent> {
        self.app
            .events(&Cover {
                aggregate: "session".to_owned(),
                root: Some(Uuid::from_bytes(worker_rules::session_root(SESSION))),
                edition: None,
            })
            .await
            .unwrap_or_default()
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .filter_map(|any| SessionEvent::from_any(any).ok())
            .collect()
    }

    /// What the person's door does for a one-off request: opens its session, which starts at once with the request.
    async fn open_session(&self) {
        self.client()
            .open_session(session_root())
            .opening(opening(&self.dir.path().join("work").display().to_string()))
            .setup(Setup {
                program: stand_in_exe().display().to_string(),
                model: String::new(),
                effort: String::new(),
                permissions: String::new(),
                project_gave: vec![],
            })
            .title(String::new())
            .messages(vec![Message {
                id: SESSION.to_owned(),
                text: TEXT.to_owned(),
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

    fn launch(&self) -> Launch {
        let work = self.dir.path().join("work").display().to_string();
        Launch {
            run: RUN.to_owned(),
            why: StartWhy::First,
            conversation: String::new(),
            owed: vec![Message {
                id: SESSION.to_owned(),
                text: TEXT.to_owned(),
                urgency: Urgency::Wake,
                from: "you".to_owned(),
                accepted: at(1),
                may_wake: true,
            }],
            given_before: vec![],
            guidance: vec![],
            commands: vec![],
            skills: vec![],
            hooks: vec![],
            denied: vec![],
            servers: vec![],
            program: stand_in_exe().display().to_string(),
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
            ways: vec![
                Urgency::Wake,
                Urgency::Steer,
                Urgency::Urgent,
                Urgency::Interrupt,
            ],
            titled: false,
            project_gave: vec![],
            opening: opening(&work),
        }
    }

    /// What `start-maker` does: the start that the session wants is made. The same start again is the same fact.
    async fn make_start(&self) {
        self.client()
            .record_start_made(session_root())
            .run(RUN.to_owned())
            .launch(self.launch())
            .send("start-made-1", LIMIT)
            .await
            .expect("recorded");
    }

    /// The daemon wants the session stopped.
    async fn stop_session(&self, n: u8) {
        self.client()
            .stop_session(session_root())
            .until(at(70))
            .send(id(n), LIMIT)
            .await
            .expect("stopped");
    }

    /// Waits until a runner has attached, which is when what waited for it is sent.
    async fn attached(&self) {
        self.door.attached().attachment_after(RUN, 1).await;
    }

    async fn end(self) {
        let _ = self.app.shutdown(Duration::ZERO).await;
        self.door
            .stop_within(Duration::from_secs(1))
            .await
            .expect("stopped");
        drop(self.dir);
    }
}

fn count(events: &[SessionEvent], f: fn(&SessionEvent) -> bool) -> usize {
    events.iter().filter(|e| f(e)).count()
}

fn session_ended(events: &[SessionEvent]) -> usize {
    count(events, |e| matches!(e, SessionEvent::SessionEnded(_)))
}

fn run_ended(events: &[SessionEvent]) -> usize {
    count(events, |e| matches!(e, SessionEvent::RunEnded(_)))
}

/// A run that ended, and the session that goes with it, as the daemon records them.
async fn whole(rig: &Rig) -> Done {
    rig.open_session().await;
    let (done, ()) = tokio::join!(
        async { serve(rig.params(), rig.host()).await.expect("served") },
        async {
            rig.attached().await;
            rig.make_start().await;
        }
    );
    done
}

#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_was_made_runs_the_agent_and_ends_the_session_with_the_answer() {
    let rig = Rig::new("life-way").await;
    let done = whole(&rig).await;
    assert_eq!(done.ending(), Some(Ending::Closed), "{:?}", done.events);
    let answer = done.answer().expect("an answer");
    assert!(!answer.is_empty(), "{:?}", done.events);
    // The agent was given the text, once.
    let received = rig.agent().events_of("received");
    assert_eq!(received.len(), 1, "{received:?}");
    assert_eq!(received[0]["text"], TEXT);
    // What the run recorded reached the session: it is started, ended, and the request ends with its run.
    rig.app.quiet().await;
    let events = rig.events().await;
    assert_eq!(
        count(&events, |e| matches!(e, SessionEvent::RunStarted(_))),
        1
    );
    assert_eq!(run_ended(&events), 1);
    assert_eq!(session_ended(&events), 1);
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_start_twice_gives_the_agent_one_text() {
    let rig = Rig::new("life-twice").await;
    rig.open_session().await;
    // The agent holds its turn, so that the second start comes while it works.
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    let (done, ()) = tokio::join!(
        async { serve(rig.params(), rig.host()).await.expect("served") },
        async {
            rig.attached().await;
            rig.make_start().await;
            rig.make_start().await;
            rig.agent()
                .wait_for("received", 1)
                .expect("the agent was given the text");
            rig.app.quiet().await;
            rig.agent().write("the tests pass").expect("written");
            rig.agent().end_turn().expect("ended");
        }
    );
    assert_eq!(done.answer().as_deref(), Some("the tests pass"));
    assert_eq!(rig.agent().events_of("received").len(), 1);
    let events = rig.events().await;
    assert_eq!(
        count(&events, |e| matches!(e, SessionEvent::StartMade(_))),
        1
    );
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_started_again_after_the_end_answers_from_its_record_and_starts_no_agent() {
    let rig = Rig::new("life-again").await;
    let first = whole(&rig).await;
    let again = serve(rig.params(), rig.host()).await.expect("served");
    assert_eq!(again.answer(), first.answer());
    assert_eq!(again.ending(), first.ending());
    assert_eq!(rig.agent().events_of("start").len(), 1);
    rig.app.quiet().await;
    assert_eq!(session_ended(&rig.events().await), 1);
    rig.end().await;
}

/// How far a run had come when its runner was killed.
#[derive(Clone, Copy, Debug)]
enum Killed {
    AfterBegun,
    AfterPrepared,
    AfterAgentStarted,
    AfterGiven,
    InATurn,
    AfterTheAnswer,
    AfterTheEnd,
}

/// The record of a run that its runner left, made as the runner makes it: the run's own store, with what the facts of the steps record. The
/// agent of a runner that is killed is gone with it, so none is started here.
async fn left_by_a_runner(rig: &Rig, how: Killed) {
    let (hold, reports) = (
        run_app::Hold::default(),
        runner_wire_grpc::GrpcReports::for_session(
            fs(),
            rig.places.run_door(RUN),
            SESSION.to_owned(),
        ),
    );
    let opened = super::open_store(&rig.host(), &rig.params(), &hold, reports)
        .await
        .expect("the store");
    let client = RunClient::new(Arc::clone(&opened.app));
    let root = || RunRoot::of(Uuid::from_bytes(worker_rules::run_root(RUN)));
    let steps = how as usize;
    client
        .begin_run(root())
        .launch(rig.launch())
        .took_over(run_v2::domain::TookOver::default())
        .send(id(40), LIMIT)
        .await
        .expect("begun");
    if steps >= Killed::AfterPrepared as usize {
        client
            .record_prepared(root())
            .servers(vec![])
            .held(vec![])
            .answered(vec![])
            .differs(vec![])
            .send("prepared", LIMIT)
            .await
            .expect("prepared");
    }
    if steps >= Killed::AfterAgentStarted as usize {
        client
            .record_agent_started(root())
            .conversation("conv-1".to_owned())
            .pid(1)
            .process_started(String::new())
            .send("started", LIMIT)
            .await
            .expect("started");
    }
    if steps >= Killed::AfterGiven as usize {
        client
            .record_message_given(root())
            .id(SESSION)
            .send("given", LIMIT)
            .await
            .expect("given");
    }
    if steps >= Killed::InATurn as usize {
        client
            .record_turn_started(root())
            .took(vec![SESSION.to_owned()])
            .typed(String::new())
            .send("turn", LIMIT)
            .await
            .expect("turn started");
    }
    if steps >= Killed::AfterTheAnswer as usize {
        client
            .record_turn_ended(root())
            .how(TurnHow::Completed)
            .text("the tests pass".to_owned())
            .goes_on(false)
            .send("answer", LIMIT)
            .await
            .expect("turn ended");
    }
    if steps >= Killed::AfterTheEnd as usize {
        client
            .record_run_ended(root())
            .how(Ending::Closed)
            .code(0)
            .signal(0)
            .goes_on_as(String::new())
            .run(RUN.to_owned())
            .send("ended", LIMIT)
            .await
            .expect("ended");
    }
    opened.app.shutdown(Duration::ZERO).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_killed_after_each_step_is_replaced_by_one_that_settles_the_run_and_tells_the_session(
) {
    for how in [
        Killed::AfterBegun,
        Killed::AfterPrepared,
        Killed::AfterAgentStarted,
        Killed::AfterGiven,
        Killed::InATurn,
        Killed::AfterTheAnswer,
        Killed::AfterTheEnd,
    ] {
        let rig = Rig::new(&format!("life-killed-{how:?}")).await;
        rig.open_session().await;
        left_by_a_runner(&rig, how).await;
        let done = serve(rig.params(), rig.host()).await.expect("served");
        // A run that had not ended is lost with its runner; one that had is told as it ended.
        let expected = match how {
            Killed::AfterTheEnd => Ending::Closed,
            _ => Ending::RunnerLost,
        };
        assert_eq!(done.ending(), Some(expected), "{how:?}: {:?}", done.events);
        // The new runner starts no agent: the one of the runner that was killed is gone with it.
        assert!(rig.agent().events_of("start").is_empty(), "{how:?}");
        rig.app.quiet().await;
        let events = rig.events().await;
        assert_eq!(run_ended(&events), 1, "{how:?}");
        assert_eq!(session_ended(&events), 1, "{how:?}");
        // And once more: nothing is told twice.
        let again = serve(rig.params(), rig.host()).await.expect("served");
        assert_eq!(again.ending(), Some(expected), "{how:?}");
        rig.app.quiet().await;
        assert_eq!(session_ended(&rig.events().await), 1, "{how:?}");
        rig.end().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_usage_limit_that_the_program_does_not_wait_out_ends_the_request_with_the_limit() {
    let rig = Rig::new("life-limit").await;
    rig.open_session().await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    let (done, ()) = tokio::join!(
        async { serve(rig.params(), rig.host()).await.expect("served") },
        async {
            rig.attached().await;
            rig.make_start().await;
            rig.agent()
                .wait_for("received", 1)
                .expect("the agent was given the text");
            rig.agent()
                .order(&json!({"op":"limit","resets_at":4_000_000_000_u64}))
                .expect("ordered");
        }
    );
    assert_eq!(done.ending(), Some(Ending::Limit), "{:?}", done.events);
    assert!(done.answer().is_none());
    rig.app.quiet().await;
    assert_eq!(session_ended(&rig.events().await), 1);
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_during_a_turn_ends_the_agent_and_the_run_as_stopped() {
    let rig = Rig::new("life-stop-turn").await;
    rig.open_session().await;
    rig.agent()
        .configure(&json!({"held": true}))
        .expect("planned");
    let (done, ()) = tokio::join!(
        async { serve(rig.params(), rig.host()).await.expect("served") },
        async {
            rig.attached().await;
            rig.make_start().await;
            rig.agent()
                .wait_for("turn-begun", 1)
                .expect("the agent is in its turn");
            rig.stop_session(5).await;
        }
    );
    assert_eq!(done.ending(), Some(Ending::Stopped), "{:?}", done.events);
    assert!(done.answer().is_none());
    rig.app.quiet().await;
    assert_eq!(session_ended(&rig.events().await), 1);
    rig.end().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_before_the_agent_has_started_ends_the_run_and_no_agent_is_left() {
    let rig = Rig::new("life-stop-first").await;
    rig.open_session().await;
    // The program is held at the moment before it is launched: the run has begun and the agent is not there.
    let moments =
        worker_test_support::TestMoments::open(&rig.dir.path().join("test-home")).expect("moments");
    moments.hold("start-before-launch").expect("held");
    let mut seams = rig.seams.clone();
    seams.moments = Arc::new(moments.clone());
    let host = Host {
        env: &rig.env,
        fs: fs(),
        places: &rig.places,
        seams: &seams,
        agent_env: crate::runner::agent_env(&seams, &WorkerName::from(SESSION)),
    };
    let (done, ()) = tokio::join!(
        async { serve(rig.params(), host).await.expect("served") },
        async {
            rig.attached().await;
            rig.make_start().await;
            let held = moments.clone();
            tokio::task::spawn_blocking(move || held.wait_held("start-before-launch", 1))
                .await
                .expect("joined")
                .expect("held");
            rig.stop_session(6).await;
            rig.app.quiet().await;
            moments.release("start-before-launch").expect("released");
        }
    );
    assert_eq!(done.ending(), Some(Ending::Stopped), "{:?}", done.events);
    rig.app.quiet().await;
    assert_eq!(session_ended(&rig.events().await), 1);
    assert!(rig.agent().events_of("start").is_empty());
    rig.end().await;
}
