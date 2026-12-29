//! What the tests of the reactors share: a run's App on a SQLite file, a body that a test scripts, and waits that are for
//! something a thread of the body does and tells (never for the clock).

#![allow(
    dead_code,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "test code: its stores, threads and condition variables are the test's own"
)]

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Payload as _, Registry};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_store_sqlite::{connect, SqliteStore};
use run::default_run::DefaultRun;
use run::domain::{RunClient, RunEvent, RunRoot};
use runner_app::default_asker::DefaultAsker;
use runner_app::default_clearer::DefaultClearer;
use runner_app::default_feeder::DefaultFeeder;
use runner_app::default_starter::DefaultStarter;
use runner_app::default_stopper::DefaultStopper;
use runner_app::{Desk, Handling, RunFacts, Wiring};
use words::domain::{Loadout, Text, Way};
use worker_ports::{
    AgentBody, Clock, DoorAddress, HandOver, NotGiven, RunId, RunRecord, StartError, StartOrder,
    WorkerAt, WorkerName,
};

/// A clock that only the test moves: `sleep_until` waits for the moment to come, with no real time in it.
pub struct TestClock {
    now: tokio::sync::watch::Sender<Duration>,
}

impl TestClock {
    pub fn new() -> Arc<TestClock> {
        Arc::new(TestClock {
            now: tokio::sync::watch::channel(Duration::from_secs(1_000)).0,
        })
    }

    /// Moves the clock on by `by`.
    pub fn pass(&self, by: Duration) {
        self.now.send_modify(|now| *now += by);
    }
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

/// How long an ask waits for an answer in a test.
pub const ASK_WAIT: Duration = Duration::from_secs(300);

pub type Shop = App<Arc<SqliteStore>>;
type Look<T> = Mutex<Option<Box<T>>>;

/// How long a test waits for what a thread of the body does. A backstop for a test that fails, never a way to decide one.
pub const BACKSTOP: Duration = Duration::from_secs(20);
pub const LIMIT: Duration = Duration::from_secs(10);

/// A body that does nothing but remember what it was asked, and answers as the test says.
#[derive(Default)]
pub struct FakeBody {
    pub started: Mutex<Vec<StartOrder>>,
    pub handed: Mutex<Vec<HandOver>>,
    /// What the run said it will hand over (`will_hand_over`), in the order told.
    pub decided: Mutex<Vec<String>>,
    /// What had been said so far at each call of `hand_over`.
    pub decided_at_hand_over: Mutex<Vec<Vec<String>>>,
    pub stops: AtomicUsize,
    answers: Mutex<VecDeque<Result<(), NotGiven>>>,
    on_hand_over: Look<dyn Fn(&HandOver) + Send>,
    on_stop: Look<dyn Fn() + Send>,
    rang: Condvar,
}

impl FakeBody {
    pub fn answering(&self, answer: Result<(), NotGiven>) {
        self.answers.lock().unwrap().push_back(answer);
    }

    pub fn on_hand_over(&self, look: impl Fn(&HandOver) + Send + 'static) {
        *self.on_hand_over.lock().unwrap() = Some(Box::new(look));
    }

    pub fn on_stop(&self, look: impl Fn() + Send + 'static) {
        *self.on_stop.lock().unwrap() = Some(Box::new(look));
    }

    /// Blocks until `ready` holds of the body, which a call of it tells.
    pub fn wait(&self, what: &str, ready: impl Fn(&FakeBody) -> bool) {
        let guard = self.answers.lock().unwrap();
        let (_guard, out) = self
            .rang
            .wait_timeout_while(guard, BACKSTOP, |_| !ready(self))
            .unwrap();
        assert!(!out.timed_out(), "did not come: {what}");
    }

    fn ring(&self) {
        let _guard = self.answers.lock().unwrap();
        self.rang.notify_all();
    }
}

impl AgentBody for FakeBody {
    fn ways(&self) -> &'static [worker_ports::Way] {
        &[
            worker_ports::Way::Wake,
            worker_ports::Way::Steer,
            worker_ports::Way::Urgent,
            worker_ports::Way::Interrupt,
        ]
    }
    fn prompts_off(&self, _: &worker_ports::Role) -> bool {
        false
    }
    fn start(&self, order: StartOrder) -> Result<(), StartError> {
        self.started.lock().unwrap().push(order);
        self.ring();
        Ok(())
    }
    fn will_hand_over(&self, messages: &[worker_ports::MessageId]) {
        self.decided
            .lock()
            .unwrap()
            .extend(messages.iter().map(ToString::to_string));
    }
    fn hand_over(&self, given: HandOver) -> Result<(), NotGiven> {
        let said = self.decided.lock().unwrap().clone();
        self.decided_at_hand_over.lock().unwrap().push(said);
        if let Some(look) = &*self.on_hand_over.lock().unwrap() {
            look(&given);
        }
        let answer = self.answers.lock().unwrap().pop_front().unwrap_or(Ok(()));
        self.handed.lock().unwrap().push(given);
        self.ring();
        answer
    }
    fn stop(&self, _: Duration) {
        if let Some(look) = &*self.on_stop.lock().unwrap() {
            look();
        }
        self.stops.fetch_add(1, Ordering::SeqCst);
        self.ring();
    }
}

pub fn uuid() -> Uuid {
    Uuid::from_bytes([7; 16])
}

pub fn root() -> RunRoot {
    RunRoot::of(uuid())
}

pub fn command(n: u8) -> Uuid {
    Uuid::from_bytes([n; 16])
}

pub fn text(id: &str, way: Way) -> Text {
    Text {
        id: id.to_owned(),
        text: format!("words of {id}"),
        way,
        from: "alice".to_owned(),
        retry: false,
    }
}

/// One run's App, with the reactors that the test asks for.
pub struct Rig {
    pub app: Arc<Shop>,
    pub handling: Arc<Handling>,
    pub body: Arc<FakeBody>,
    pub facts: Arc<RunFacts>,
    pub desk: Arc<Desk>,
    pub clock: Arc<TestClock>,
}

#[expect(
    clippy::disallowed_methods,
    reason = "a test's App on a store of its own, in its own directory"
)]
pub async fn open(file: &Path, reactors: bool) -> Rig {
    let store = Arc::new(SqliteStore::over(
        connect::to_write(file, &connect::Settings::default())
            .await
            .expect("the store opens"),
    ));
    let handling = Arc::new(Handling::default());
    let mut registry = Registry::new();
    run::register_run(&mut registry, DefaultRun::default).expect("registered");
    if reactors {
        runner_app::register_starter(
            &mut registry,
            DefaultStarter {
                handling: Arc::clone(&handling),
            },
        )
        .expect("starter");
        runner_app::register_feeder(
            &mut registry,
            DefaultFeeder {
                handling: Arc::clone(&handling),
            },
        )
        .expect("feeder");
        runner_app::register_stopper(
            &mut registry,
            DefaultStopper {
                handling: Arc::clone(&handling),
            },
        )
        .expect("stopper");
        runner_app::register_clearer(
            &mut registry,
            DefaultClearer {
                handling: Arc::clone(&handling),
            },
        )
        .expect("clearer");
        runner_app::register_asker(
            &mut registry,
            DefaultAsker {
                handling: Arc::clone(&handling),
            },
        )
        .expect("asker");
    }
    let app = Arc::new(
        App::builder(store, registry, TokioTime::new())
            .spawn_on(Arc::new(TokioSpawn::current()))
            .start()
            .await
            .expect("the app starts"),
    );
    let body = Arc::new(FakeBody::default());
    let facts = Arc::new(RunFacts::new(RunClient::new(Arc::clone(&app)), uuid()));
    let record: Arc<dyn RunRecord> = facts.clone();
    let _ = record;
    let clock = TestClock::new();
    let desk = Arc::new(Desk::new(
        RunClient::new(Arc::clone(&app)),
        uuid(),
        clock.clone(),
        ASK_WAIT,
        tokio::runtime::Handle::current(),
    ));
    handling.wire(Wiring {
        body: body.clone(),
        facts: Arc::clone(&facts),
        desk: Arc::clone(&desk),
        worker: WorkerName::from("amber-quiet-heron"),
        run: RunId::from("amber-quiet-heron.1"),
        at: WorkerAt::Pipes,
        door: DoorAddress::new("http://127.0.0.1:1", "r.not-a-secret"),
        grace: Duration::from_secs(1),
        ask_wait: ASK_WAIT,
        runtime: tokio::runtime::Handle::current(),
    });
    Rig {
        app,
        handling,
        body,
        facts,
        desk,
        clock,
    }
}

pub fn loadout() -> Loadout {
    Loadout {
        role: "worker".to_owned(),
        program: "claude".to_owned(),
        folder: "/work".to_owned(),
        guidance: "be kind".to_owned(),
        place: "host".to_owned(),
        ways: vec![Way::Wake, Way::Steer, Way::Urgent, Way::Interrupt],
        fragments: Vec::new(),
        library_folder: String::new(),
        library_home: String::new(),
        items: Vec::new(),
        ..Loadout::default()
    }
}

impl Rig {
    pub fn client(&self) -> RunClient {
        RunClient::new(Arc::clone(&self.app))
    }

    /// The process's own `BeginRun`, accepted, as the life of the process does it.
    pub async fn begin(&self, texts: Vec<Text>) {
        self.begin_taking(texts, &[], false).await;
    }

    /// As [`Rig::begin`], with `taken` of the texts held by the conversation that the agent resumes.
    pub async fn begin_taking(&self, texts: Vec<Text>, taken: &[&str], over: bool) {
        let ids: Vec<String> = taken.iter().map(|t| (*t).to_owned()).collect();
        // Said before the record is, as the program says it: the reactors act only in the run that this process began, and one that
        // sees the run's beginning first would let it go by and start nothing.
        self.handling.began();
        let begun = self
            .client()
            .begin_run(root())
            .worker("amber-quiet-heron")
            .loadout(loadout())
            .resume(if taken.is_empty() { "" } else { "c0" })
            .texts(texts)
            .taken(if over { Vec::new() } else { ids.clone() })
            .answered(if over {
                vec![run::domain::Answered {
                    messages: ids,
                    text: String::new(),
                }]
            } else {
                Vec::new()
            })
            .protocol(1)
            .send(command(1), LIMIT)
            .await
            .expect("begins");
        assert!(begun.accepted().is_some());
    }

    /// Every event of the run's stream, in order.
    pub async fn recorded(&self) -> Vec<RunEvent> {
        events(&self.app).await
    }

    /// The names of the recorded events, in order.
    pub async fn names(&self) -> Vec<&'static str> {
        names(&self.recorded().await)
    }

    /// Waits until the handlers that the last record woke have finished.
    pub async fn quiet(&self) {
        self.app.quiet().await;
    }
}

pub async fn events(app: &Shop) -> Vec<RunEvent> {
    let cover = Cover {
        aggregate: "run".to_owned(),
        root: Some(uuid()),
        edition: None,
    };
    let pages = app.events(&cover).await.expect("the stream reads");
    pages
        .iter()
        .filter_map(angzarr_embedded::angzarr_router::page_event)
        .map(|any| RunEvent::from_any(any).expect("a run's event"))
        .collect()
}

pub fn names(events: &[RunEvent]) -> Vec<&'static str> {
    events
        .iter()
        .map(|e| match e {
            RunEvent::RunBegun(_) => "RunBegun",
            RunEvent::MessagePosted(_) => "MessagePosted",
            RunEvent::MessageHandedOver(_) => "MessageHandedOver",
            RunEvent::StopAsked(_) => "StopAsked",
            RunEvent::AgentStarted(_) => "AgentStarted",
            RunEvent::TurnStarted(_) => "TurnStarted",
            RunEvent::TurnEnded(_) => "TurnEnded",
            RunEvent::MessageRefused(_) => "MessageRefused",
            RunEvent::MessageMaybeGiven(_) => "MessageMaybeGiven",
            RunEvent::PermissionAsked(_) => "PermissionAsked",
            RunEvent::PermissionEnded(_) => "PermissionEnded",
            RunEvent::RunOver(_) => "RunOver",
            RunEvent::LimitWaiting(_) => "LimitWaiting",
            RunEvent::ClearAsked(_) => "ClearAsked",
            RunEvent::ClearDue(_) => "ClearDue",
            RunEvent::TextWritten(_) => "TextWritten",
            RunEvent::GuidanceGiven(_) => "GuidanceGiven",
        })
        .collect()
}

/// What the body tells its record through: the facts of the run, or what gathers before them.
pub fn recorder(rig: &Rig) -> Arc<dyn RunRecord> {
    gathering(rig).1
}

/// The gatherer of the rig's run, with the record that goes through it and the tail it tells the daemon by.
pub fn gathering(
    rig: &Rig,
) -> (
    Arc<runner_app::Gathering>,
    Arc<dyn RunRecord>,
    Arc<runner_app::Tail>,
) {
    let tail = Arc::new(runner_app::Tail::default());
    let gathering = runner_app::Gathering::new(
        Arc::clone(&rig.facts),
        rig.clock.clone(),
        tokio::runtime::Handle::current(),
        Arc::clone(&tail),
        "amber-quiet-heron.1",
    );
    let record: Arc<dyn RunRecord> = Arc::new(runner_app::Recording(Arc::clone(&gathering)));
    (gathering, record, tail)
}
