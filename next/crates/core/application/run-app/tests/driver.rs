//! The reactor `agent-driver` in a run's own App, with a body that a test scripts: what each event of the run makes it do, once, and
//! what the facts of the body make the run record. Nothing here waits for the clock: the waits are for something a thread of the body
//! does and tells, and a backstop that fails the test.
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::too_many_lines,
    reason = "test code: its stores, threads and condition variables are the test's own"
)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Duration;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Payload as _, Registry};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_store_sqlite::{connect, SqliteStore};
use run_app::default_agent_driver::DefaultAgentDriver;
use run_app::{Desk, Driving, DrivingSetting, Facts};
use run_v2::default_run::DefaultRun;
use run_v2::domain::{AskHow, RunClient, RunEvent, RunRoot};
use test_dir::TestDir;
use words_v2::domain::{Ending, Kind, Launch, Opening, Place, StartWhy, Waits};
use worker_ports::{
    AgentBody, Clock, ConversationId, DoorAddress, HandOver, NotGiven, Process, RunRecord, Seen,
    StartError, StartOrder, TurnEnd, WorkerAt, WorkerName,
};

const RUN: &str = "call-1.1";
const LIMIT: Duration = Duration::from_secs(10);
const BACKSTOP: Duration = Duration::from_secs(20);
const ASK_WAIT: Duration = Duration::from_secs(300);

type Shop = App<Arc<SqliteStore>>;

/// A clock that only the test moves.
struct TestClock {
    now: tokio::sync::watch::Sender<Duration>,
}

impl Clock for TestClock {
    fn now(&self) -> worker_rules::At {
        worker_rules::At::from_unix(*self.now.borrow())
    }

    fn sleep_until(&self, at: worker_rules::At) -> futures::future::BoxFuture<'_, ()> {
        let mut now = self.now.subscribe();
        Box::pin(async move {
            while *now.borrow_and_update() < at.since_epoch() {
                if now.changed().await.is_err() {
                    return;
                }
            }
        })
    }
}

/// A body that remembers what it was asked and, as a program does, tells what it saw to the run's facts: that it is up when it is
/// started, and that it has exited when it is stopped.
#[derive(Default)]
struct FakeBody {
    record: OnceLock<Arc<dyn RunRecord>>,
    runtime: OnceLock<tokio::runtime::Handle>,
    started: Mutex<Vec<StartOrder>>,
    handed: Mutex<Vec<HandOver>>,
    answers: Mutex<Vec<Result<(), NotGiven>>>,
    stops: AtomicUsize,
    /// The interrupts that were asked for.
    cuts: AtomicUsize,
    /// An agent that was started by another run of this process is there.
    there: std::sync::atomic::AtomicBool,
    /// The start waits for the test to let it go.
    hold_start: Arc<Mutex<bool>>,
    released: Arc<Condvar>,
    /// What `wait` sleeps on, apart from what its predicates look at.
    gate: Mutex<()>,
    rang: Condvar,
}

impl FakeBody {
    /// What the program tells, from a thread of the body's own.
    fn tell(&self, seen: Seen) {
        let record = self.record.get().expect("wired").clone();
        self.runtime
            .get()
            .expect("wired")
            .block_on(record.tell(seen))
            .expect("told");
    }

    /// What the program tells, from the test.
    async fn said(&self, seen: Seen) {
        let record = self.record.get().expect("wired").clone();
        record.tell(seen).await.expect("told");
    }

    fn ring(&self) {
        let _guard = self.gate.lock().unwrap();
        self.rang.notify_all();
    }

    /// Blocks until `ready` holds of the body, which a call of it tells.
    fn wait(&self, what: &str, ready: impl Fn(&FakeBody) -> bool) {
        let guard = self.gate.lock().unwrap();
        let (_guard, out) = self
            .rang
            .wait_timeout_while(guard, BACKSTOP, |_| !ready(self))
            .unwrap();
        assert!(!out.timed_out(), "did not come: {what}");
    }

    fn started(&self) -> usize {
        self.started.lock().unwrap().len()
    }
}

impl AgentBody for FakeBody {
    fn ways(&self) -> &'static [worker_ports::Way] {
        &[worker_ports::Way::Wake]
    }
    fn prompts_off(&self, _: &worker_ports::Role) -> bool {
        false
    }
    /// Returns at once, as the real body's start does: the birth goes on in a thread of its own, held while the test holds it.
    fn start(&self, order: StartOrder) -> Result<(), StartError> {
        self.started.lock().unwrap().push(order);
        self.ring();
        let (held, released) = (Arc::clone(&self.hold_start), Arc::clone(&self.released));
        let (record, runtime) = (
            self.record.get().expect("wired").clone(),
            self.runtime.get().expect("wired").clone(),
        );
        std::thread::spawn(move || {
            {
                let mut held = held.lock().unwrap();
                while *held {
                    held = released.wait(held).unwrap();
                }
            }
            runtime
                .block_on(record.tell(Seen::AgentStarted {
                    conversation: ConversationId::from("conv-1"),
                    process: Process {
                        pid: 41,
                        started: "t".to_owned(),
                        place: String::new(),
                    },
                    empty: false,
                }))
                .expect("told");
        });
        Ok(())
    }
    fn hand_over(&self, given: HandOver) -> worker_ports::Written {
        self.handed.lock().unwrap().push(given);
        self.ring();
        let mut answers = self.answers.lock().unwrap();
        worker_ports::Written::done(if answers.is_empty() {
            Ok(())
        } else {
            answers.remove(0)
        })
    }
    fn interrupt(&self) -> worker_ports::Written {
        self.cuts.fetch_add(1, Ordering::SeqCst);
        self.ring();
        worker_ports::Written::done(Ok(()))
    }
    fn stop(&self, _: Duration) {
        // An agent that was never started has nothing to end, as the real body's stop finds none.
        if self.started() == 0 && !self.there.load(Ordering::SeqCst) {
            return;
        }
        self.stops.fetch_add(1, Ordering::SeqCst);
        self.tell(Seen::AgentExited {
            code: Some(0),
            signal: None,
            detail: String::new(),
        });
        self.ring();
    }
}

/// The record of the run read for the time that its start was judged with, as the runner's own door reads it.
struct ReadsTheStart {
    app: Arc<Shop>,
}

impl run_app::AskTime for ReadsTheStart {
    fn of_the_end(&self, call: &str) -> futures::future::BoxFuture<'_, Option<run_app::Settled>> {
        let call = call.to_owned();
        Box::pin(async move {
            let cover = Cover {
                aggregate: "run".to_owned(),
                root: Some(Uuid::from_bytes(worker_rules::run_root(RUN))),
                edition: None,
            };
            let pages = self.app.events(&cover).await.ok()?;
            pages
                .iter()
                .filter_map(angzarr_embedded::angzarr_router::page_event)
                .filter_map(|any| RunEvent::from_any(any).ok())
                .find_map(|e| match e {
                    RunEvent::AskEnded(a) if a.call == call => Some(run_app::Settled {
                        how: a.how,
                        option: a.option,
                    }),
                    _ => None,
                })
        })
    }

    fn of_the_start(&self) -> futures::future::BoxFuture<'_, Option<Duration>> {
        Box::pin(async move {
            let cover = Cover {
                aggregate: "run".to_owned(),
                root: Some(Uuid::from_bytes(worker_rules::run_root(RUN))),
                edition: None,
            };
            let pages = self.app.events(&cover).await.ok()?;
            pages
                .iter()
                .filter_map(angzarr_embedded::angzarr_router::page_event)
                .filter_map(|any| RunEvent::from_any(any).ok())
                .find_map(|e| match e {
                    RunEvent::RunBegun(b) if b.launch.waits.ask > 0 => {
                        Some(Duration::from_secs(u64::from(b.launch.waits.ask)))
                    }
                    _ => None,
                })
        })
    }
}

struct Rig {
    _dir: TestDir,
    app: Arc<Shop>,
    body: Arc<FakeBody>,
    driving: Arc<Driving>,
    clock: Arc<TestClock>,
}

fn root() -> RunRoot {
    RunRoot::of(Uuid::from_bytes(worker_rules::run_root(RUN)))
}

fn opening() -> Opening {
    Opening {
        name: "call-1".to_owned(),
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
        run: RUN.to_owned(),
        why: StartWhy::First,
        conversation: String::new(),
        request: "check the tests".to_owned(),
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
            ask: 0,
        },
        missing: vec![],
        ways: vec![],
        titled: false,
        project_gave: vec![],
        trusted: false,
        library_home: String::new(),
        leave_out: vec![],
        opening: opening(),
    }
}

/// One run's App with the reactor; `began` says whether this process began the run.
async fn rig(name: &str, began: bool) -> Rig {
    rig_reading(name, began, None).await
}

async fn rig_reading(name: &str, began: bool, reading: Option<Arc<dyn run_app::Reading>>) -> Rig {
    rig_of(name, began, reading, WorkerAt::Pipes, true).await
}

async fn rig_at(
    name: &str,
    began: bool,
    reading: Option<Arc<dyn run_app::Reading>>,
    at: WorkerAt,
) -> Rig {
    rig_of(name, began, reading, at, true).await
}

async fn rig_of(
    name: &str,
    began: bool,
    reading: Option<Arc<dyn run_app::Reading>>,
    at: WorkerAt,
    one_off: bool,
) -> Rig {
    let dir = TestDir::new(name);
    let store = Arc::new(SqliteStore::over(
        connect::to_write(&dir.path().join("run.db"), &connect::Settings::default())
            .await
            .expect("the store opens"),
    ));
    let cell = Arc::new(std::sync::OnceLock::new());
    let mut registry = Registry::new();
    registry
        .with(run_v2::adapters::Run(DefaultRun::default()))
        .expect("registered");
    registry
        .with(run_app::adapters::AgentDriver(DefaultAgentDriver {
            driving: cell.clone(),
        }))
        .expect("agent-driver");
    let app = Arc::new(
        App::builder(store, registry, TokioTime::new())
            .spawn_on(Arc::new(TokioSpawn::current()))
            .start()
            .await
            .expect("the app starts"),
    );
    let body = Arc::new(FakeBody::default());
    let runtime = tokio::runtime::Handle::current();
    let clock = Arc::new(TestClock {
        now: tokio::sync::watch::channel(Duration::from_secs(1_000)).0,
    });
    let facts = Arc::new(Facts::new(
        RunClient::new(Arc::clone(&app)),
        RUN,
        one_off,
        clock.clone(),
    ));
    let record: Arc<dyn RunRecord> = facts.clone();
    let _ = body.record.set(record);
    let _ = body.runtime.set(runtime.clone());
    let desk = Arc::new(Desk::new(
        RunClient::new(Arc::clone(&app)),
        Arc::clone(&facts),
        clock.clone(),
        ASK_WAIT,
        Arc::new(ReadsTheStart {
            app: Arc::clone(&app),
        }),
        runtime.clone(),
    ));
    let mut driving = Driving::new(
        body.clone(),
        facts,
        desk,
        DrivingSetting {
            worker: WorkerName::from("call-1"),
            at,
            door: DoorAddress::new("http://127.0.0.1:1", "r.not-a-secret"),
            grace: Duration::from_secs(1),
            ask_wait: ASK_WAIT,
        },
        runtime,
    );
    if let Some(reading) = reading {
        driving = driving.reading(reading);
    }
    let driving = Arc::new(driving);
    // A process that did not begin the run has no hold for its reactor.
    if began {
        let _ = cell.set(Arc::clone(&driving));
    }
    Rig {
        _dir: dir,
        app,
        body,
        driving,
        clock,
    }
}

impl Rig {
    fn client(&self) -> RunClient {
        RunClient::new(Arc::clone(&self.app))
    }

    async fn begin(&self, id: u8) {
        self.client()
            .begin_run(root())
            .launch(launch())
            .took_over(run_v2::domain::TookOver::default())
            .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([id; 16])).within(LIMIT))
            .await
            .expect("begun");
    }

    async fn events(&self) -> Vec<RunEvent> {
        let cover = Cover {
            aggregate: "run".to_owned(),
            root: Some(Uuid::from_bytes(worker_rules::run_root(RUN))),
            edition: None,
        };
        self.app
            .events(&cover)
            .await
            .unwrap_or_default()
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .filter_map(|any| RunEvent::from_any(any).ok())
            .collect()
    }

    /// Waits until `ready` holds of the run's events, which the body's facts and the reactor's work bring about on other tasks.
    async fn until(&self, ready: impl Fn(&[RunEvent]) -> bool) -> Vec<RunEvent> {
        let mut changed = self.driving.facts.changed();
        tokio::time::timeout(BACKSTOP, async {
            loop {
                self.app.quiet().await;
                let events = self.events().await;
                if ready(&events) {
                    return events;
                }
                let _ = changed.changed().await;
            }
        })
        .await
        .expect("it comes")
    }

    async fn until_over(&self) -> Vec<RunEvent> {
        self.until(|events| events.iter().any(|e| matches!(e, RunEvent::RunEnded(_))))
            .await
    }
}

fn names(events: &[RunEvent]) -> Vec<String> {
    events
        .iter()
        .map(|e| format!("{e:?}").split('(').next().unwrap_or("").to_owned())
        .collect()
}

fn count(events: &[RunEvent], name: &str) -> usize {
    names(events).iter().filter(|e| *e == name).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_that_begins_is_prepared_started_given_its_text_and_ended_when_its_turn_is_answered()
{
    let rig = rig("driver-way", true).await;
    rig.begin(1).await;
    rig.body
        .wait("the text is given", |b| b.handed.lock().unwrap().len() == 1);
    {
        let started = rig.body.started.lock().unwrap();
        assert_eq!(started.len(), 1);
        assert_eq!(started[0].directory, std::path::PathBuf::from("/work"));
        assert_eq!(started[0].role.name, "default");
    }
    assert_eq!(rig.body.handed.lock().unwrap()[0].text, "check the tests");
    // The text is on record as given before the program's turn begins (a turn that began first would have taken it).
    rig.until(|events| count(events, "MessageGiven") == 1).await;
    // The program takes the text, answers it, and its turn ends: the one-off request is answered, and the run ends.
    rig.body
        .said(Seen::TurnStarted {
            names: vec!["call-1".to_owned()],
            prompt: String::new(),
            joins: false,
        })
        .await;
    rig.body
        .said(Seen::TurnEnded {
            names: vec!["call-1".to_owned()],
            prompt: String::new(),
            how: TurnEnd::Answered,
            text: "the tests pass".to_owned(),
            during_execution: false,
        })
        .await;
    let events = rig.until_over().await;
    assert_eq!(
        names(&events),
        [
            "RunBegun",
            "RunPrepared",
            "AgentStarted",
            "MessageHandedOver",
            "MessageGiven",
            "TurnStarted",
            "TurnEnded",
            "EndAsked",
            "EndBegun",
            "RunEnded",
        ],
        "{events:?}"
    );
    let Some(RunEvent::RunEnded(ended)) = events.last() else {
        panic!("not ended")
    };
    assert_eq!(ended.how, Ending::Closed);
    assert_eq!(rig.body.stops.load(Ordering::SeqCst), 1);
    let answer = events.iter().find_map(|e| match e {
        RunEvent::TurnEnded(t) => Some(t.text.clone()),
        _ => None,
    });
    assert_eq!(answer.as_deref(), Some("the tests pass"));
}

/// What a person types into is given the message with its tag, so that its conversation shows that it holds it; a child is given the text.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_for_a_terminal_is_tagged_with_its_id_sender_and_way_and_one_for_a_child_is_not()
{
    let rig = rig_at("driver-tag", true, None, WorkerAt::Terminal).await;
    rig.begin(1).await;
    rig.body
        .wait("the text is given", |b| b.handed.lock().unwrap().len() == 1);
    assert_eq!(
        rig.body.handed.lock().unwrap()[0].text,
        "<message id=\"call-1\" from=\"you\" way=\"wake\">check the tests</message>"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_same_begin_twice_starts_one_agent_and_gives_one_text() {
    let rig = rig("driver-twice", true).await;
    rig.begin(1).await;
    rig.body
        .wait("the text is given", |b| b.handed.lock().unwrap().len() == 1);
    // Another command id, the same run: the run refuses it, and nothing more is started or given.
    let again = rig
        .client()
        .begin_run(root())
        .launch(launch())
        .took_over(run_v2::domain::TookOver::default())
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([2; 16])).within(LIMIT))
        .await
        .expect("answered");
    assert!(matches!(again, angzarr_embedded::Answer::Refused(_)));
    rig.begin(1).await;
    rig.app.quiet().await;
    assert_eq!(rig.body.started(), 1);
    assert_eq!(rig.body.handed.lock().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_process_that_did_not_begin_the_run_acts_in_nothing() {
    let rig = rig("driver-not-begun", false).await;
    rig.begin(1).await;
    rig.app.quiet().await;
    let events = rig.events().await;
    assert_eq!(names(&events), ["RunBegun"], "{events:?}");
    assert_eq!(rig.body.started(), 0);
    assert_eq!(rig.body.stops.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_that_came_before_the_run_began_ends_it_as_soon_as_it_has_and_no_agent_is_started() {
    let rig = rig("driver-stop-first", true).await;
    rig.client()
        .stop_run(root())
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([3; 16])).within(LIMIT))
        .await
        .expect("stopped");
    rig.app.quiet().await;
    // The begin that comes after ends at once, as stopped: the program is not started for it.
    rig.begin(1).await;
    let events = rig.until_over().await;
    assert_eq!(
        names(&events),
        ["StopAsked", "RunBegun", "RunEnded"],
        "{events:?}"
    );
    assert_eq!(rig.body.started(), 0);
    assert_eq!(rig.body.stops.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_in_a_turn_ends_the_agent_once_and_the_run_as_stopped() {
    let rig = rig("driver-stop-turn", true).await;
    rig.begin(1).await;
    rig.body
        .wait("the text is given", |b| b.handed.lock().unwrap().len() == 1);
    rig.until(|events| count(events, "MessageGiven") == 1).await;
    rig.body
        .said(Seen::TurnStarted {
            names: vec!["call-1".to_owned()],
            prompt: String::new(),
            joins: false,
        })
        .await;
    for n in [4, 5] {
        rig.client()
            .stop_run(root())
            .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([n; 16])).within(LIMIT))
            .await
            .expect("stopped");
    }
    let events = rig.until_over().await;
    assert_eq!(count(&events, "StopAsked"), 1, "{events:?}");
    let Some(RunEvent::RunEnded(ended)) = events.last() else {
        panic!("not ended")
    };
    assert_eq!(ended.how, Ending::Stopped);
    // The turn that was cut is recorded first, on purpose and with what it had taken, and the end leaves nothing.
    assert!(
        events
            .iter()
            .any(|e| matches!(e, RunEvent::TurnEnded(t) if t.on_purpose && t.took == ["call-1"])),
        "{events:?}"
    );
    assert!(!ended.left, "{events:?}");
    assert_eq!(rig.body.stops.load(Ordering::SeqCst), 1);
}

/// A start that is under way holds nobody: the reactor has gone on, and a stop that is recorded while the birth is held is acted on at once.
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_that_comes_while_the_start_is_held_is_acted_on_at_once() {
    let rig = rig("driver-stop-hung-start", true).await;
    *rig.body.hold_start.lock().unwrap() = true;
    rig.begin(1).await;
    rig.body.wait("the start is held", |b| b.started() == 1);
    rig.client()
        .stop_run(root())
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([4; 16])).within(LIMIT))
        .await
        .expect("stopped");
    rig.body.wait("the agent is ended", |b| {
        b.stops.load(Ordering::SeqCst) == 1
    });
    *rig.body.hold_start.lock().unwrap() = false;
    rig.body.released.notify_all();
    let events = rig.until_over().await;
    let Some(RunEvent::RunEnded(ended)) = events.last() else {
        panic!("not ended")
    };
    assert_eq!(ended.how, Ending::Stopped);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ask_that_nobody_answers_is_declined_when_its_time_is_over_and_the_end_is_on_record_before_the_agent_hears(
) {
    let rig = rig("driver-ask", true).await;
    rig.begin(1).await;
    rig.body
        .wait("the text is given", |b| b.handed.lock().unwrap().len() == 1);
    let desk = Arc::clone(&rig.driving.desk);
    let asking = tokio::spawn(async move {
        desk.ask("call-9", "Bash", b"ls".to_vec(), vec!["allow".to_owned()])
            .await
    });
    // The ask is on record; its time has not come.
    rig.until(|events| count(events, "AskRaised") == 1).await;
    assert!(!asking.is_finished());
    rig.clock.now.send_modify(|now| *now += ASK_WAIT);
    let settled = tokio::time::timeout(BACKSTOP, asking)
        .await
        .expect("answered")
        .expect("joined")
        .expect("settled");
    assert_eq!(settled.how, AskHow::Declined);
    // The agent has heard: the end of the request is on record already.
    let events = rig.events().await;
    assert_eq!(count(&events, "EndAsked"), 1, "{events:?}");
    // The request is ended at the ask nobody answered, and its agent with it.
    let events = rig.until_over().await;
    let Some(RunEvent::RunEnded(ended)) = events.last() else {
        panic!("not ended")
    };
    assert_eq!(ended.how, Ending::AskUnanswered, "{events:?}");
    assert_eq!(rig.body.stops.load(Ordering::SeqCst), 1);
}

/// A call that has its answer is let go of, and the same call again (the client tries twice with one call id) gets the same answer from
/// the run's record.
#[tokio::test(flavor = "multi_thread")]
async fn an_ask_that_has_its_answer_is_let_go_of_and_the_same_call_again_gets_the_same_answer() {
    let rig = started_and_given_by("driver-ask-let-go", false).await;
    let desk = Arc::clone(&rig.driving.desk);
    let first = Arc::clone(&desk);
    let asking = tokio::spawn(async move {
        first
            .ask("call-9", "Bash", b"ls".to_vec(), vec!["allow".to_owned()])
            .await
    });
    rig.until(|events| count(events, "AskRaised") == 1).await;
    assert_eq!(desk.open_calls(), 1);
    rig.clock.now.send_modify(|now| *now += ASK_WAIT);
    let settled = tokio::time::timeout(BACKSTOP, asking)
        .await
        .expect("answered")
        .expect("joined")
        .expect("settled");
    assert_eq!(settled.how, AskHow::Declined);
    assert_eq!(desk.open_calls(), 0, "the desk holds an ask that is over");
    let again = tokio::time::timeout(
        BACKSTOP,
        desk.ask("call-9", "Bash", b"ls".to_vec(), vec!["allow".to_owned()]),
    )
    .await
    .expect("a repeat of the call is answered, not left waiting")
    .expect("settled");
    assert_eq!(again, settled);
    assert_eq!(desk.open_calls(), 0);
}

/// The record cannot be written when the time of the ask is over: the call that waits (a person's own worker's agent) is told that nobody
/// answered all the same, and the record follows. An ask is declined in time, not when the store is back.
#[tokio::test(flavor = "multi_thread")]
async fn an_ask_is_declined_in_time_though_the_record_cannot_be_written() {
    let rig = started_and_given_by("driver-ask-unwritable", false).await;
    let desk = Arc::clone(&rig.driving.desk);
    let asking = tokio::spawn(async move {
        desk.ask("call-9", "Bash", b"ls".to_vec(), vec!["allow".to_owned()])
            .await
    });
    rig.until(|events| count(events, "AskRaised") == 1).await;
    // The run's record is gone: nothing can be written to it now.
    rig.app.shutdown(Duration::ZERO).await;
    rig.clock.now.send_modify(|now| *now += ASK_WAIT);
    let settled = tokio::time::timeout(BACKSTOP, asking)
        .await
        .expect("the call is answered, not left waiting for a record that cannot be written")
        .expect("joined")
        .expect("settled");
    assert_eq!(settled.how, AskHow::Declined);
    // What still tries to tell the record gives up, as the run's end does.
    rig.driving.facts.close();
}

/// A one-off request whose record cannot be written when the time of its ask is over: the agent is not told "declined" before the end of
/// the request is on record, so that it cannot go on and answer first.
#[tokio::test(flavor = "multi_thread")]
async fn a_one_off_request_is_not_told_that_its_ask_was_declined_before_its_end_is_on_record() {
    let rig = started_and_given_by("driver-ask-unwritable-one-off", true).await;
    let desk = Arc::clone(&rig.driving.desk);
    let mut asking = tokio::spawn(async move {
        desk.ask("call-9", "Bash", b"ls".to_vec(), vec!["allow".to_owned()])
            .await
    });
    rig.until(|events| count(events, "AskRaised") == 1).await;
    rig.app.shutdown(Duration::ZERO).await;
    rig.clock.now.send_modify(|now| *now += ASK_WAIT);
    // Longer than the record is given before a person's own agent is told.
    let early = tokio::time::timeout(Duration::from_millis(2500), &mut asking).await;
    assert!(
        early.is_err(),
        "told before the end is on record: {early:?}"
    );
    rig.driving.facts.close();
    asking.abort();
}

async fn started_and_given(name: &str) -> Rig {
    started_and_given_by(name, true).await
}

async fn started_and_given_by(name: &str, one_off: bool) -> Rig {
    let rig = rig_of(name, true, None, WorkerAt::Pipes, one_off).await;
    rig.begin(1).await;
    rig.body
        .wait("the text is given", |b| b.handed.lock().unwrap().len() == 1);
    rig.until(|events| count(events, "MessageGiven") == 1).await;
    rig
}

fn turn(rig_text: &str) -> Seen {
    Seen::TurnEnded {
        names: vec!["call-1".to_owned()],
        prompt: String::new(),
        how: TurnEnd::Failed(rig_text.to_owned()),
        text: String::new(),
        during_execution: false,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_was_cut_is_recorded_as_cut_and_settles_nothing() {
    let rig = started_and_given("driver-cut").await;
    rig.body
        .said(Seen::TurnStarted {
            names: vec!["call-1".to_owned()],
            prompt: String::new(),
            joins: false,
        })
        .await;
    rig.body
        .said(Seen::TurnEnded {
            names: vec!["call-1".to_owned()],
            prompt: String::new(),
            how: TurnEnd::Cut,
            text: String::new(),
            during_execution: false,
        })
        .await;
    // A cut that nobody asked for is the death of the program: its exit ends the run.
    rig.body
        .said(Seen::AgentExited {
            code: None,
            signal: Some(9),
            detail: String::new(),
        })
        .await;
    let events = rig.until_over().await;
    let turn = events.iter().find_map(|e| match e {
        RunEvent::TurnEnded(t) => Some(t.clone()),
        _ => None,
    });
    let turn = turn.expect("a turn ended");
    assert_eq!(turn.how, words_v2::domain::TurnHow::Cut);
    assert!(turn.settles.is_empty(), "{turn:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_failed_has_its_own_word_and_its_reason_and_answers_nothing() {
    let rig = started_and_given("driver-failed").await;
    rig.body
        .said(Seen::TurnStarted {
            names: vec!["call-1".to_owned()],
            prompt: String::new(),
            joins: false,
        })
        .await;
    rig.body.said(turn("the provider said no")).await;
    let events = rig.until_over().await;
    let turn = events
        .iter()
        .find_map(|e| match e {
            RunEvent::TurnEnded(t) => Some(t.clone()),
            _ => None,
        })
        .expect("a turn ended");
    assert_eq!(turn.how, words_v2::domain::TurnHow::Failed);
    assert_eq!(turn.text, "the provider said no");
    assert!(turn.settles.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_one_off_request_whose_turn_ended_at_the_limit_ends_with_it_and_the_time_that_was_named()
{
    let rig = started_and_given("driver-limit").await;
    let at = worker_rules::At::from_unix(Duration::from_secs(4_000_000_000));
    rig.body.said(Seen::LimitReached { until: Some(at) }).await;
    // The turn's end tells the limit again, and names no time: the run has the one that was named.
    rig.body.said(Seen::LimitReached { until: None }).await;
    rig.body
        .said(Seen::TurnStarted {
            names: vec!["call-1".to_owned()],
            prompt: String::new(),
            joins: false,
        })
        .await;
    rig.body
        .said(Seen::TurnEnded {
            names: vec!["call-1".to_owned()],
            prompt: String::new(),
            how: TurnEnd::Limit,
            text: "the limit".to_owned(),
            during_execution: false,
        })
        .await;
    // The run asks for the end, and the reactor ends the program, whose exit the run knows for the limit's.
    rig.body.wait("the agent is ended", |b| {
        b.stops.load(Ordering::SeqCst) == 1
    });
    let events = rig.until_over().await;
    let Some(RunEvent::RunEnded(ended)) = events.last() else {
        panic!("not ended")
    };
    assert_eq!(ended.how, Ending::Limit, "{events:?}");
    assert_eq!(
        ended.until,
        angzarr_embedded::Timestamp::constant(4_000_000_000, 0)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_the_agent_refused_is_offered_again_after_the_next_turns_end() {
    // A child's run, not a one-off request's: its turn's end does not end the run.
    let rig = rig_of("driver-refused", true, None, WorkerAt::Pipes, false).await;
    rig.body
        .answers
        .lock()
        .unwrap()
        .push(Err(NotGiven::NotTaken(worker_ports::NotTaken::new("busy"))));
    rig.client()
        .begin_run(root())
        .launch(Launch {
            request: String::new(),
            opening: Opening {
                kind: Kind::Child,
                ..opening()
            },
            ..launch()
        })
        .took_over(run_v2::domain::TookOver::default())
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([1; 16])).within(LIMIT))
        .await
        .expect("begun");
    rig.until(|events| count(events, "AgentStarted") == 1).await;
    rig.client()
        .post_message(root())
        .items(vec![words_v2::domain::Item {
            id: "m1".to_owned(),
            text: "words".to_owned(),
            urgency: words_v2::domain::Urgency::Wake,
            guidance: false,
            place: 0,
            from: "boss".to_owned(),
            accepted: angzarr_embedded::Timestamp::constant(2, 0),
            passed_before: false,
        }])
        .run(RUN.to_owned())
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([9; 16])).within(LIMIT))
        .await
        .expect("posted");
    rig.until(|events| count(events, "MessageNotTaken") == 1)
        .await;
    assert_eq!(rig.body.handed.lock().unwrap().len(), 1);
    // A turn of the program's own begins and ends: what it refused is offered again.
    rig.body
        .said(Seen::TurnStarted {
            names: vec![],
            prompt: String::new(),
            joins: false,
        })
        .await;
    rig.body
        .said(Seen::TurnEnded {
            names: vec![],
            prompt: String::new(),
            how: TurnEnd::Answered,
            text: String::new(),
            during_execution: false,
        })
        .await;
    rig.body.wait("it is offered again", |b| {
        b.handed.lock().unwrap().len() == 2
    });
}

#[tokio::test(flavor = "multi_thread")]
async fn a_late_give_that_the_run_ignored_does_not_use_up_the_id_of_the_real_one() {
    let rig = rig("driver-given-twice", true).await;
    *rig.body.hold_start.lock().unwrap() = true;
    rig.begin(1).await;
    rig.body.wait("the start is held", |b| b.started() == 1);
    // A give of a message that is not on its way is ignored by the run; it is told under an id of its own.
    rig.driving.facts.given("call-1").await.expect("told");
    *rig.body.hold_start.lock().unwrap() = false;
    rig.body.released.notify_all();
    rig.until(|events| count(events, "MessageGiven") == 1).await;
}

/// A reading that finds the one server that was judged is not the one that is there.
struct Differing;

impl run_app::Reading for Differing {
    fn read(&self, _: &Launch) -> run_app::Readout {
        run_app::Readout {
            differs: vec!["server search has changed".to_owned()],
            read: None,
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_is_not_the_one_judged_ends_the_run_before_any_agent_is_started() {
    let rig = rig_reading("driver-differs", true, Some(Arc::new(Differing))).await;
    rig.begin(1).await;
    let events = rig.until_over().await;
    let Some(RunEvent::RunEnded(ended)) = events.last() else {
        panic!("not ended")
    };
    assert_eq!(ended.how, Ending::ServerDiffers, "{events:?}");
    assert_eq!(ended.reason, "server search has changed");
    assert_eq!(
        ended.differs,
        ["server search has changed"],
        "the name of what differs goes the whole way"
    );
    // It was judged and prepared; the start read it again, and it differed, so nothing was started.
    assert_eq!(rig.body.started(), 0);
}

/// A reading that fails with a panic: a guard never fails open.
struct Panicking;

impl run_app::Reading for Panicking {
    fn read(&self, _: &Launch) -> run_app::Readout {
        panic!("the comparison failed")
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_comparison_that_fails_refuses_the_start_and_no_agent_is_started_without_its_guards() {
    let rig = rig_reading("driver-panics", true, Some(Arc::new(Panicking))).await;
    rig.begin(1).await;
    let events = rig.until_over().await;
    let Some(RunEvent::RunEnded(ended)) = events.last() else {
        panic!("not ended")
    };
    assert_eq!(ended.how, Ending::ServerDiffers, "{events:?}");
    assert_eq!(rig.body.started(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_run_that_was_lost_in_a_turn_has_the_turn_cut_and_ends_as_lost() {
    // What a runner that finds the run begun and not ended does: the turn that was running is cut, then the run is lost.
    let rig = started_and_given("driver-lost").await;
    rig.body
        .said(Seen::TurnStarted {
            names: vec!["call-1".to_owned()],
            prompt: String::new(),
            joins: false,
        })
        .await;
    rig.driving.facts.lost().await.expect("told");
    let events = rig.until_over().await;
    let Some(RunEvent::RunEnded(ended)) = events.last() else {
        panic!("not ended")
    };
    assert_eq!(ended.how, Ending::RunnerLost, "{events:?}");
    assert!(ended.turn_cut);
    assert_eq!(
        count(&events, "EndAsked"),
        0,
        "a lost run is not an end that was asked for"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_ask_waits_the_time_that_the_start_was_judged_with() {
    let rig = rig("driver-ask-setting", true).await;
    // The start says two minutes, whatever the process was given.
    let mut launch = launch();
    launch.waits.ask = 120;
    rig.client()
        .begin_run(root())
        .launch(launch)
        .took_over(run_v2::domain::TookOver::default())
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([1; 16])).within(LIMIT))
        .await
        .expect("begun");
    rig.body
        .wait("the text is given", |b| b.handed.lock().unwrap().len() == 1);
    let desk = Arc::clone(&rig.driving.desk);
    let asking = tokio::spawn(async move {
        desk.ask("call-7", "Bash", b"ls".to_vec(), vec!["allow".to_owned()])
            .await
    });
    rig.until(|events| count(events, "AskRaised") == 1).await;
    rig.clock
        .now
        .send_modify(|now| *now += Duration::from_secs(120));
    let settled = tokio::time::timeout(BACKSTOP, asking)
        .await
        .expect("it is declined when the two minutes are over")
        .expect("joined")
        .expect("settled");
    assert_eq!(settled.how, AskHow::Declined);
}

/// A typed clear: the agent is there already, in the process that began the run before. The run that takes over starts nothing, and what
/// ends the run ends that agent.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_that_took_over_starts_no_agent_and_its_stop_ends_the_one_that_is_there() {
    let rig = rig("took-over", true).await;
    rig.body.there.store(true, Ordering::SeqCst);
    rig.client()
        .begin_run(root())
        .launch(launch())
        .took_over(run_v2::domain::TookOver {
            from_run: "call-0.1".to_owned(),
            pid: 41,
            process_started: "t".to_owned(),
            conversation: "conv-2".to_owned(),
            old_conversation: String::new(),
        })
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([1; 16])).within(LIMIT))
        .await
        .expect("begun");
    rig.app.quiet().await;
    assert_eq!(
        rig.body.started(),
        0,
        "an agent was started for a take-over"
    );
    rig.client()
        .stop_run(root())
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([2; 16])).within(LIMIT))
        .await
        .expect("stopped");
    let events = rig.until_over().await;
    assert_eq!(count(&events, "RunEnded"), 1);
    assert_eq!(
        count(&events, "RunPrepared"),
        0,
        "a take-over reads its servers again"
    );
    assert_eq!(
        rig.body.stops.load(Ordering::SeqCst),
        1,
        "the agent that is there was not ended"
    );
    assert_eq!(rig.body.started(), 0);
}

/// A clear that the person types ends the run as cleared and names the run that goes on in the same process; the agent is not stopped.
#[tokio::test(flavor = "multi_thread")]
async fn a_typed_clear_ends_the_run_as_cleared_naming_the_run_that_goes_on_and_stops_no_agent() {
    let rig = rig("typed-clear", true).await;
    rig.begin(1).await;
    rig.until(|events| {
        events
            .iter()
            .any(|e| matches!(e, RunEvent::AgentStarted(_)))
    })
    .await;
    rig.driving.facts.cleared("call-1.2").await.expect("told");
    let events = rig.until_over().await;
    let ended = events
        .iter()
        .find_map(|e| match e {
            RunEvent::RunEnded(ended) => Some(ended),
            _ => None,
        })
        .expect("the run ended");
    assert_eq!(ended.how, Ending::Cleared);
    assert_eq!(ended.goes_on_as, "call-1.2");
    assert_eq!(
        rig.body.stops.load(Ordering::SeqCst),
        0,
        "the agent was stopped"
    );
}

/// The program ends with the hang-up that the system sends when the terminal is closed, before her command has heard it: the run ends as
/// stopped, as the command's own hearing of the hang-up would have ended it.
async fn a_hang_up_ends_it(
    name: &str,
    gone: bool,
    code: Option<i32>,
    signal: Option<i32>,
) -> Ending {
    let rig = started_and_given(name).await;
    rig.driving
        .facts
        .terminal_is_gone_when(Arc::new(move || gone));
    rig.body
        .said(Seen::AgentExited {
            code,
            signal,
            detail: String::new(),
        })
        .await;
    let events = rig.until_over().await;
    let Some(RunEvent::RunEnded(ended)) = events.last() else {
        panic!("not ended")
    };
    ended.how
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_ended_by_the_hang_up_of_a_terminal_that_is_gone_ends_the_run_as_stopped() {
    assert_eq!(
        a_hang_up_ends_it("driver-hup-gone", true, None, Some(SIGHUP)).await,
        Ending::Stopped
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_leaves_with_the_code_of_the_hang_up_of_a_terminal_that_is_gone_is_stopped_too(
) {
    assert_eq!(
        a_hang_up_ends_it("driver-hup-code", true, Some(128 + SIGHUP), None).await,
        Ending::Stopped
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_hang_up_of_the_program_alone_while_the_terminal_is_there_is_still_a_kill() {
    assert_eq!(
        a_hang_up_ends_it("driver-hup-alone", false, None, Some(SIGHUP)).await,
        Ending::Killed
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn another_signal_of_a_terminal_that_is_gone_is_still_a_kill() {
    assert_eq!(
        a_hang_up_ends_it("driver-kill-gone", true, None, Some(9)).await,
        Ending::Killed
    );
}

/// The signal that a closed terminal sends to what runs on it.
const SIGHUP: i32 = 1;

// ---- the look into the conversation is at the hand-over, for a message that was passed to a run before

/// A reading whose conversation holds the message, and has answered it or not.
struct Looking {
    held: bool,
    answered: bool,
    /// The one conversation that holds it; every conversation where none is named.
    only: Option<&'static str>,
}

impl run_app::Reading for Looking {
    fn read(&self, _: &Launch) -> run_app::Readout {
        run_app::Readout {
            differs: Vec::new(),
            read: None,
        }
    }
    fn holds(&self, _: &str, conversation: &str, _: &str) -> run_app::Held {
        let here = self.only.is_none_or(|c| c == conversation);
        run_app::Held {
            held: self.held && here,
            answered: self.answered && here,
        }
    }
}

/// A run with its agent up and its request given, and a message that an earlier run was passed posted to it.
async fn with_a_message_passed_before(name: &str, held: bool, answered: bool) -> Rig {
    passed_before_and(name, held, answered, true).await
}

/// The same, as the agent is told to go on with the turn that was cut or not.
async fn passed_before_and(name: &str, held: bool, answered: bool, goes_on: bool) -> Rig {
    let rig = rig_reading(
        name,
        true,
        Some(Arc::new(Looking {
            held,
            answered,
            only: None,
        })),
    )
    .await;
    rig.client()
        .begin_run(root())
        .launch(Launch {
            resumes_cut_turn: goes_on,
            conversation: "conv-0".to_owned(),
            ..launch()
        })
        .took_over(run_v2::domain::TookOver::default())
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([1; 16])).within(LIMIT))
        .await
        .expect("begun");
    rig.body
        .wait("the text is given", |b| b.handed.lock().unwrap().len() == 1);
    rig.until(|events| count(events, "MessageGiven") == 1).await;
    rig.client()
        .post_message(root())
        .items(vec![words_v2::domain::Item {
            id: "m2".to_owned(),
            text: "now the docs".to_owned(),
            urgency: words_v2::domain::Urgency::Wake,
            guidance: false,
            place: 0,
            from: "boss".to_owned(),
            accepted: angzarr_embedded::Timestamp::constant(2, 0),
            passed_before: true,
        }])
        .run(RUN.to_owned())
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([9; 16])).within(LIMIT))
        .await
        .expect("posted");
    rig
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_the_conversation_does_not_hold_is_given_as_new() {
    let rig = with_a_message_passed_before("driver-look-not-held", false, false).await;
    rig.body
        .wait("m2 is given", |b| b.handed.lock().unwrap().len() == 2);
    let events = rig.until(|events| count(events, "MessageGiven") == 2).await;
    assert!(matches!(
        events.iter().rev().find_map(|e| match e { RunEvent::MessageGiven(g) => Some(g), _ => None }),
        Some(g) if !g.held && !g.answered
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_the_conversation_holds_and_has_not_answered_is_not_given_again_and_counts_as_given(
) {
    let rig = with_a_message_passed_before("driver-look-held", true, false).await;
    let events = rig.until(|events| count(events, "MessageGiven") == 2).await;
    assert_eq!(rig.body.handed.lock().unwrap().len(), 1, "only the request");
    assert!(matches!(
        events.iter().rev().find_map(|e| match e { RunEvent::MessageGiven(g) => Some(g), _ => None }),
        Some(g) if g.held && !g.answered && g.id.is_empty()
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_the_conversation_holds_and_has_answered_is_reported_answered_and_not_given()
{
    let rig = with_a_message_passed_before("driver-look-answered", true, true).await;
    let events = rig.until(|events| count(events, "MessageGiven") == 2).await;
    assert_eq!(rig.body.handed.lock().unwrap().len(), 1);
    assert!(matches!(
        events.iter().rev().find_map(|e| match e { RunEvent::MessageGiven(g) => Some(g), _ => None }),
        Some(g) if g.held && g.answered && g.id == "m2" && g.run == RUN
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_the_conversation_holds_without_a_turn_to_go_on_with_is_not_noted_as_written(
) {
    // The agent was not told to go on with the cut turn: it waits for a prompt, so no turn answers what it holds, and the body must not
    // count a turn as running for it (a wake would be refused, and nothing would offer it again).
    let rig = passed_before_and("driver-look-held-waits", true, false, false).await;
    let events = rig.until(|events| count(events, "MessageGiven") == 2).await;
    assert_eq!(rig.body.handed.lock().unwrap().len(), 1, "not given again");
    assert!(matches!(
        events.iter().rev().find_map(|e| match e { RunEvent::MessageGiven(g) => Some(g), _ => None }),
        Some(g) if g.held && !g.answered
    ));
}

/// A run that took over after a typed clear: the agent is there, in the new conversation, and m1, that the old run was passed and
/// that its failed turn had taken, is posted to it. The reading knows which conversation holds m1.
async fn after_a_typed_clear(name: &str, held: bool, answered: bool) -> Rig {
    let rig = rig_reading(
        name,
        true,
        Some(Arc::new(Looking {
            held,
            answered,
            only: Some("conv-old"),
        })),
    )
    .await;
    rig.body.there.store(true, Ordering::SeqCst);
    rig.client()
        .begin_run(root())
        .launch(Launch {
            opening: Opening {
                kind: Kind::Child,
                ..opening()
            },
            request: String::new(),
            // As the runner makes it: the launch of the run that goes on names the new conversation.
            conversation: "conv-new".to_owned(),
            ..launch()
        })
        .took_over(run_v2::domain::TookOver {
            from_run: "call-1.0".to_owned(),
            pid: 41,
            process_started: "t".to_owned(),
            conversation: "conv-new".to_owned(),
            old_conversation: "conv-old".to_owned(),
        })
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([1; 16])).within(LIMIT))
        .await
        .expect("begun");
    rig.client()
        .post_message(root())
        .items(vec![words_v2::domain::Item {
            id: "m1".to_owned(),
            text: "words of m1".to_owned(),
            urgency: words_v2::domain::Urgency::Wake,
            guidance: false,
            place: 0,
            from: "boss".to_owned(),
            accepted: angzarr_embedded::Timestamp::constant(2, 0),
            passed_before: true,
        }])
        .run(RUN.to_owned())
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([9; 16])).within(LIMIT))
        .await
        .expect("posted");
    rig
}

/// m1 was given, its turn failed, she typed /clear: the old conversation holds m1 and nothing answered it, and the new one has none of
/// it. m1 is given to the new agent; her own next completed turn does not name it and does not cross it off.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_a_turn_before_a_typed_clear_took_and_failed_is_given_to_the_new_agent_and_owed_after_her_own_turn(
) {
    let rig = after_a_typed_clear("driver-clear-owed", true, false).await;
    rig.body.wait("m1 is given to the new agent", |b| {
        b.handed.lock().unwrap().len() == 1
    });
    let events = rig.until(|events| count(events, "MessageGiven") == 1).await;
    assert!(matches!(
        events.iter().find_map(|e| match e { RunEvent::MessageGiven(g) => Some(g), _ => None }),
        Some(g) if !g.held && !g.answered
    ));
    // Her own turn, which names nothing, is over: m1 is still owed.
    rig.body
        .said(Seen::TurnStarted {
            names: vec![],
            prompt: "p1".to_owned(),
            joins: false,
        })
        .await;
    rig.body
        .said(Seen::TurnEnded {
            names: vec![],
            prompt: "p1".to_owned(),
            how: TurnEnd::Answered,
            text: String::new(),
            during_execution: false,
        })
        .await;
    let events = rig.until(|events| count(events, "TurnEnded") == 1).await;
    let ended = events
        .iter()
        .find_map(|e| match e {
            RunEvent::TurnEnded(t) => Some(t),
            _ => None,
        })
        .expect("her turn ended");
    assert!(
        !ended.settles.iter().any(|id| id == "m1"),
        "m1 was crossed off by a turn that never had it: {:?}",
        ended.settles
    );
}

/// What the old conversation holds and has answered is answered: it is not given again.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_the_conversation_before_a_typed_clear_answered_is_reported_answered_and_not_given(
) {
    let rig = after_a_typed_clear("driver-clear-answered", true, true).await;
    let events = rig.until(|events| count(events, "MessageGiven") == 1).await;
    assert_eq!(rig.body.handed.lock().unwrap().len(), 0);
    assert!(matches!(
        events.iter().find_map(|e| match e { RunEvent::MessageGiven(g) => Some(g), _ => None }),
        Some(g) if g.held && g.answered && g.id == "m1"
    ));
}

/// An interrupt that waits for a running turn is written as the cut, once, in its place among the writes; the turn's end, which is the
/// program's word, hands the message over.
#[tokio::test(flavor = "multi_thread")]
async fn an_interrupt_that_waits_for_a_running_turn_is_written_as_the_cut_and_the_turns_end_hands_it_over(
) {
    let rig = rig_of("driver-cut-asked", true, None, WorkerAt::Pipes, false).await;
    rig.client()
        .begin_run(root())
        .launch(Launch {
            request: String::new(),
            ways: vec![
                words_v2::domain::Urgency::Interrupt,
                words_v2::domain::Urgency::Wake,
            ],
            opening: Opening {
                kind: Kind::Child,
                ..opening()
            },
            ..launch()
        })
        .took_over(run_v2::domain::TookOver::default())
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([1; 16])).within(LIMIT))
        .await
        .expect("begun");
    rig.until(|events| count(events, "AgentStarted") == 1).await;
    let post = |id: &str, urgency, n: u8| {
        let item = words_v2::domain::Item {
            id: id.to_owned(),
            text: format!("words of {id}"),
            urgency,
            guidance: false,
            place: 0,
            from: "boss".to_owned(),
            accepted: angzarr_embedded::Timestamp::constant(i64::from(n), 0),
            passed_before: false,
        };
        rig.client()
            .post_message(root())
            .items(vec![item])
            .run(RUN.to_owned())
            .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([n; 16])).within(LIMIT))
    };
    post("m1", words_v2::domain::Urgency::Wake, 20)
        .await
        .expect("posted");
    rig.until(|events| count(events, "MessageGiven") == 1).await;
    rig.body
        .said(Seen::TurnStarted {
            names: vec!["m1".to_owned()],
            prompt: String::new(),
            joins: false,
        })
        .await;
    post("m2", words_v2::domain::Urgency::Interrupt, 21)
        .await
        .expect("posted");
    rig.body
        .wait("the cut is written", |b| b.cuts.load(Ordering::SeqCst) == 1);
    assert_eq!(
        rig.body.handed.lock().unwrap().len(),
        1,
        "m2 waits for the end"
    );
    rig.body
        .said(Seen::TurnEnded {
            names: vec![],
            prompt: String::new(),
            how: TurnEnd::Cut,
            text: String::new(),
            during_execution: false,
        })
        .await;
    rig.body
        .wait("m2 is written", |b| b.handed.lock().unwrap().len() == 2);
    assert_eq!(rig.body.cuts.load(Ordering::SeqCst), 1);
}
