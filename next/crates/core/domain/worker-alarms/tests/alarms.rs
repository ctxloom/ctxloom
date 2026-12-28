//! The worker's alarms through a real `App` on SQLite files: a restart that is due while the process was dead
//! comes after it is back, a stop cancels it, and the window between the worker's event and its alarm policy is
//! closed by `catch_up`. The time is the test's: it passes when a test says so, and a day takes no longer than a second.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the test is files, a runtime and a clock"
)]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use angzarr_embedded::angzarr_bus::stop;
use angzarr_embedded::angzarr_ports::BoxFuture;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::catch_up_request::Scope;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::CatchUpBehind;
use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Registry, Time, Timestamp};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_scheduler::domain::SchedulerAggregateClient;
use angzarr_store_sqlite::sqlx::sqlite::SqliteConnectOptions;
use angzarr_store_sqlite::sqlx::{self, SqlitePool};
use angzarr_store_sqlite::{connect, SqliteStore};
use test_dir::TestDir;
use tokio::sync::watch;
use words::domain::{Ending, Loadout, Text, Way};
use worker::default_worker::DefaultWorker;
use worker::domain::{
    Caller, Kind, Made, Origin, Times, WorkerClient, WorkerRoot, Worktree, WorktreeRecord,
};
use worker_alarms::default_worker_alarms::DefaultWorkerAlarms;

const NAME: &str = "brisk-copper-moth";
const RUN1: &str = "brisk-copper-moth.1";
const LIMIT: Duration = Duration::from_secs(10);

/// The test's clock: it passes only when told, and says how many times the alarm clock has gone to sleep, which
/// it does after each look at the list, so that a test knows a look is over without waiting a moment for it.
#[derive(Clone)]
struct Passing {
    start: Duration,
    passed: Arc<watch::Sender<Duration>>,
    sleeps: Arc<watch::Sender<u32>>,
}

impl Passing {
    fn new() -> Passing {
        Passing {
            start: Duration::from_secs(1_000_000),
            passed: Arc::new(watch::channel(Duration::ZERO).0),
            sleeps: Arc::new(watch::channel(0).0),
        }
    }

    fn pass(&self, span: Duration) {
        self.passed.send_modify(|passed| *passed += span);
    }

    fn sleeps(&self) -> u32 {
        *self.sleeps.borrow()
    }

    /// Until the alarm clock has looked at the list and gone to sleep, `more` times since `before`.
    async fn looked(&self, before: u32, more: u32) {
        let mut sleeps = self.sleeps.subscribe();
        sleeps
            .wait_for(|n| *n >= before + more)
            .await
            .expect("the clock is there");
    }

    /// A minute passes and the clock looks, and again: the second look began when nothing was in flight, so every
    /// alarm that was set before this call and is due has been told to the scheduler by it.
    async fn settle(&self) {
        for _ in 0..2 {
            let before = self.sleeps();
            self.pass(Duration::from_secs(60));
            self.looked(before, 1).await;
        }
    }
}

impl Time for Passing {
    fn sleep(&self, after: Duration) -> BoxFuture<'_, ()> {
        let end = *self.passed.borrow() + after;
        let mut passed = self.passed.subscribe();
        self.sleeps.send_modify(|n| *n += 1);
        Box::pin(async move {
            let _ = passed.wait_for(|passed| *passed >= end).await;
        })
    }

    fn now(&self) -> Timestamp {
        Timestamp::UNIX_EPOCH
            .checked_add(self.start + *self.passed.borrow())
            .unwrap_or(Timestamp::MAX)
    }

    fn steady(&self) -> Duration {
        *self.passed.borrow()
    }

    fn draw(&self) -> f64 {
        0.5
    }
}

/// One daemon: the worker, its alarm policy (unless the test leaves it out) and the scheduler, on one SQLite file,
/// and the clock of the alarms on the test's time.
struct Node {
    app: Arc<App<Arc<SqliteStore>>>,
    pool: SqlitePool,
    stop: Box<dyn FnOnce() + Send>,
    clock: tokio::task::JoinHandle<()>,
}

impl Node {
    async fn start(dir: &Path, time: &Passing, policy: bool) -> Node {
        let file = dir.join("daemon.db");
        let connections = connect::to_write(&file, &connect::Settings::default())
            .await
            .expect("a store");
        let store = Arc::new(SqliteStore::over(connections));
        let pool = SqlitePool::connect_with(SqliteConnectOptions::new().filename(&file))
            .await
            .expect("a pool");
        let mut registry = Registry::new();
        worker::register_worker(&mut registry, DefaultWorker::default).expect("the worker");
        if policy {
            worker_alarms::register_worker_alarms(&mut registry, DefaultWorkerAlarms)
                .expect("the policy");
        }
        let alarms = angzarr_scheduler::register(&mut registry, pool.clone())
            .await
            .expect("the scheduler");
        // The App itself is on the real time: a call's limit would be over the moment the test clock moved.
        let app = App::builder(Arc::clone(&store), registry, TokioTime::new())
            .spawn_on(Arc::new(TokioSpawn::current()))
            .start()
            .await
            .expect("the app");
        let app = Arc::new(app);
        let (stopper, stopped) = stop();
        let clock = alarms.clock(
            SchedulerAggregateClient::new(Arc::clone(&app)),
            time.clone(),
        );
        let before = time.sleeps();
        let clock = tokio::spawn(clock.run(stopped, |e| eprintln!("alarm clock: {e}")));
        // Started when it has looked once: what came due while nothing ran has been told to the scheduler.
        time.looked(before, 1).await;
        Node {
            app,
            pool,
            stop: Box::new(move || stopper.fire()),
            clock,
        }
    }

    /// The process dies: its clock stops and its App goes, and what was recorded stays in the file.
    async fn die(self) {
        (self.stop)();
        self.clock.await.expect("the clock ended");
        self.app.shutdown(Duration::ZERO).await;
    }

    fn client(&self) -> WorkerClient {
        WorkerClient::new(Arc::clone(&self.app))
    }

    async fn events(&self) -> Vec<String> {
        let pages = self.app.events(&cover()).await.expect("the stream");
        pages
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .map(|any| {
                let full = angzarr_embedded::type_name(&any.type_url);
                full.rsplit('.').next().unwrap_or(full).to_string()
            })
            .collect()
    }

    /// The alarms that are set, by name.
    async fn alarms(&self) -> Vec<String> {
        sqlx::query_scalar("SELECT alarm_id FROM \"projector-scheduler-list\" ORDER BY alarm_id")
            .fetch_all(&self.pool)
            .await
            .expect("the list")
    }
}

fn root() -> WorkerRoot {
    WorkerRoot::of(Uuid::from_bytes(
        *uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, NAME.as_bytes()).as_bytes(),
    ))
}

fn cover() -> Cover {
    Cover {
        aggregate: "worker".to_string(),
        root: Some(root().uuid().clone()),
        edition: None,
    }
}

fn id(text: &str) -> Uuid {
    Uuid::from_bytes(*uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, text.as_bytes()).as_bytes())
}

fn times() -> Times {
    Times {
        first_wait: angzarr_embedded::SignedDuration::from_secs(5),
        longest_wait: angzarr_embedded::SignedDuration::from_secs(60),
        give_up_after: angzarr_embedded::SignedDuration::from_secs(3600),
    }
}

/// A child with its first run connected, handed its task, and in the turn on it.
async fn working(node: &Node) {
    let loadout = Loadout {
        role: "developer".to_string(),
        place: "host".to_string(),
        prompts_on: true,
        ..Loadout::default()
    };
    let task = Text {
        id: "t1".to_string(),
        text: "check the tests".to_string(),
        way: Way::Wake,
        from: "amber-quiet-heron".to_string(),
        retry: false,
    };
    let tree = Worktree {
        record: WorktreeRecord::Made(Made {
            folder: "/w".to_string(),
            branch: "b".to_string(),
            first_commit: "c".to_string(),
            left_out: vec![],
        }),
    };
    node.client()
        .open_worker(root())
        .name(NAME)
        .kind(Kind::Child)
        .orchestrator("amber-quiet-heron")
        .loadout(loadout)
        .task(task)
        .title("check the tests")
        .worktree(tree)
        .role_found(true)
        .prompts_off_allowed(false)
        .times(times())
        .send(id("open"), LIMIT)
        .await
        .expect("opened");
    let c = WorkerClient::new(Arc::clone(&node.app));
    c.record_runner_connected(root())
        .run(RUN1)
        .protocol(1)
        .pid(7)
        .at(Timestamp::UNIX_EPOCH)
        .send("connected", LIMIT)
        .await
        .expect("told");
    c.record_handed_over(root())
        .run(RUN1)
        .message("t1")
        .send("handed", LIMIT)
        .await
        .expect("told");
}

/// The run that was in the turn is killed, seen at `at`.
async fn crash(node: &Node, run: &str, fact: &str, at: Timestamp) {
    node.client()
        .record_run_ended(root())
        .run(run)
        .ending(Ending::Killed)
        .code(0)
        .signal(9)
        .at(at)
        .limit_until(Timestamp::UNIX_EPOCH)
        .detail("")
        .send(fact, LIMIT)
        .await
        .expect("told");
}

async fn stop_it(node: &Node) {
    let caller = Caller {
        origin: Origin::Person,
        worker: String::new(),
    };
    node.client()
        .stop_worker(root())
        .caller(caller)
        .stop_by(Timestamp::constant(2_000_000, 0))
        .send(id("stop"), LIMIT)
        .await
        .expect("stopped");
}

fn count(events: &[String], name: &str) -> usize {
    events.iter().filter(|e| *e == name).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_that_is_due_while_the_process_was_dead_comes_after_it_is_back() {
    let dir = TestDir::new("worker-alarms-dead");
    let time = Passing::new();
    let node = Node::start(dir.path(), &time, true).await;
    working(&node).await;
    crash(&node, RUN1, "ended", time.now()).await;
    node.app.quiet().await;
    assert_eq!(
        node.alarms().await,
        ["restart"],
        "the policy set the alarm for the restart"
    );
    assert_eq!(count(&node.events().await, "RunWished"), 1);
    node.die().await;

    // The wait is over while nothing runs.
    time.pass(Duration::from_secs(3600));
    let back = Node::start(dir.path(), &time, true).await;
    back.app.quiet().await;
    let events = back.events().await;
    assert_eq!(
        count(&events, "RunWished"),
        2,
        "{events:?}: the run that was due is wished once it is back"
    );
    assert!(back.alarms().await.is_empty());
    back.die().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_title_that_met_a_usage_limit_is_wanted_again_when_it_has_lifted_also_after_a_death() {
    let dir = TestDir::new("worker-alarms-title");
    let time = Passing::new();
    let node = Node::start(dir.path(), &time, true).await;
    working(&node).await;
    node.client()
        .record_title_called(root())
        .key(0)
        .attempt(0)
        .send("called", LIMIT)
        .await
        .expect("told");
    let lifts = Timestamp::constant(1_000_600, 0);
    node.client()
        .record_title_failed(root())
        .key(0)
        .why("usage limit")
        .retry_at(lifts)
        .send("failed", LIMIT)
        .await
        .expect("told");
    node.app.quiet().await;
    assert_eq!(node.alarms().await, ["title-retry"]);
    assert_eq!(count(&node.events().await, "TitleWanted"), 1);
    node.die().await;

    time.pass(Duration::from_secs(3600));
    let back = Node::start(dir.path(), &time, true).await;
    back.app.quiet().await;
    time.settle().await;
    back.app.quiet().await;
    assert_eq!(
        count(&back.events().await, "TitleWanted"),
        2,
        "the title is wanted once more when the limit has lifted"
    );
    back.die().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_cancels_the_restart_that_was_due() {
    let dir = TestDir::new("worker-alarms-stop");
    let time = Passing::new();
    let node = Node::start(dir.path(), &time, true).await;
    working(&node).await;
    crash(&node, RUN1, "ended", time.now()).await;
    node.app.quiet().await;
    assert_eq!(node.alarms().await, ["restart"]);
    stop_it(&node).await;
    node.app.quiet().await;
    assert!(
        node.alarms().await.is_empty(),
        "the alarm was cancelled, not only voided"
    );

    time.pass(Duration::from_secs(30 * 24 * 3600));
    time.settle().await;
    node.app.quiet().await;
    assert_eq!(
        count(&node.events().await, "RunWished"),
        1,
        "no new run in thirty days"
    );
    node.die().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_window_between_the_workers_event_and_its_policy_is_closed_by_catch_up() {
    let dir = TestDir::new("worker-alarms-window");
    let time = Passing::new();
    // The worker decided and recorded, and the process died before its policy ran: the policy is not even registered.
    let node = Node::start(dir.path(), &time, false).await;
    working(&node).await;
    crash(&node, RUN1, "ended", time.now()).await;
    node.app.quiet().await;
    assert!(node.alarms().await.is_empty(), "no policy, no alarm");
    node.die().await;

    time.pass(Duration::from_secs(3600));
    let back = Node::start(dir.path(), &time, true).await;
    back.app.quiet().await;
    assert_eq!(
        count(&back.events().await, "RunWished"),
        1,
        "nothing is due that nobody knows of"
    );
    let behind = Scope::Behind(CatchUpBehind { aggregate: None });
    let mut caught = back
        .app
        .catch_up(&(), "policy-worker-alarms", behind)
        .await
        .expect("a catch-up");
    while let Some(one) = caught.next().await {
        one.expect("caught up");
    }
    back.app.quiet().await;
    // Its time has passed, so the clock fires it, at once or at its next look; either way it is told.
    time.settle().await;
    back.app.quiet().await;
    let events = back.events().await;
    assert_eq!(
        count(&events, "RunWished"),
        2,
        "{events:?}: the policy saw the event, and the alarm fired"
    );
    assert!(back.alarms().await.is_empty());
    back.die().await;
}
