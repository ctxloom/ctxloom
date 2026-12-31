//! The daemon's read models follow the runner's aggregate `run` directly: the runner's own application runs a projector whose handler
//! is the daemon (angzarr's `ProjectorService`, called over the runners' door, plain calls beside `Attach`). Events arrive in order; a
//! daemon that is away is waited for and nothing is lost; an event told twice shows once; the position of the handler stays with the
//! runner; a handler that is slow or stuck holds up neither the run's policies nor its commands.

mod common;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use angzarr_embedded::angzarr_router::cpb::{
    self, PolicyService, ProjectRequest, ProjectResponse, ProjectorService, ReactRequest,
    ReactResponse,
};
use angzarr_embedded::angzarr_router::error::{CodedError, RetryableStatus};
use angzarr_embedded::angzarr_router::page_event;
use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::{
    component_descriptor, ComponentDescriptor, PolicyDescriptor, ProjectorDescriptor, Uuid,
};
use angzarr_embedded::{BoxFuture, Deadline, Registry};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_store_sqlite::{connect, SqliteStore};
use common::{fs, Silent};
use run_v2::default_run::DefaultRun;
use run_v2::domain::{RunClient, RunRoot};
use runner_door::{open, projector_service, RunDoorKeys, RunnersDoor};
use runner_wire_grpc::GrpcProjector;
use test_dir::TestDir;
use tokio::sync::{watch, Notify};
use words_v2::domain::{Item, Urgency};
use worker_ports::RunDoor as _;

type Shop = App<Arc<SqliteStore>>;

const LIMIT: Duration = Duration::from_secs(10);
const WORKER: &str = "amber-quiet-heron";
/// The daemon's projectors, each with a handler and a position of its own.
const NAMES: [&str; 3] = ["worker-list", "transcript", "inbox"];
const RUN: &str = "amber-quiet-heron.1";

/// What the test does to a call that the daemon's handler has taken: it says so, and waits to be let go.
#[derive(Default)]
struct Block {
    reached: Notify,
    release: Notify,
}

/// Event types by stream root and sequence.
type Model = BTreeMap<(Vec<u8>, u64), String>;

/// The daemon's handler for the runs' events: a read model keyed by the event's stream and sequence, so that an event told twice
/// shows once, and the calls it had, in order.
#[derive(Clone, Default)]
struct View {
    model: Arc<Mutex<Model>>,
    calls: Arc<Mutex<Vec<u64>>>,
    arrived: Arc<watch::Sender<usize>>,
    /// Holds the next call, after it is taken.
    block: Arc<Mutex<Option<Arc<Block>>>>,
    /// Takes the next event and says that it did not: the answer is lost.
    lose_next_answer: Arc<AtomicUsize>,
}

impl ProjectorService for View {
    fn project<'a>(
        &'a self,
        request: &'a ProjectRequest,
        _: Deadline,
    ) -> BoxFuture<'a, Result<ProjectResponse, CodedError>> {
        Box::pin(async move {
            let book = request.events.clone().unwrap_or_default();
            let root = book
                .cover
                .and_then(|c| c.root)
                .map(|r| r.value.to_vec())
                .unwrap_or_default();
            for page in &book.pages {
                let at = page.plain_sequence();
                let what = page_event(page)
                    .map(|a| a.type_url.clone())
                    .unwrap_or_default();
                self.model.lock().unwrap().insert((root.clone(), at), what);
                self.calls.lock().unwrap().push(at);
            }
            self.arrived.send_modify(|n| *n += book.pages.len());
            let block = self.block.lock().unwrap().clone();
            if let Some(block) = block {
                block.reached.notify_one();
                block.release.notified().await;
            }
            if self
                .lose_next_answer
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok()
            {
                return Err(CodedError::retryable_bug(
                    RetryableStatus::Unavailable,
                    "view-answer-lost",
                    [],
                ));
            }
            Ok(ProjectResponse::default())
        })
    }
}

impl View {
    fn new() -> View {
        View {
            arrived: Arc::new(watch::channel(0).0),
            ..View::default()
        }
    }

    /// Returns once the handler has been handed `n` events in all (a repeat counts again).
    async fn until_handed(&self, n: usize) {
        let mut seen = self.arrived.subscribe();
        tokio::time::timeout(LIMIT, seen.wait_for(|got| *got >= n))
            .await
            .expect("the events arrive")
            .expect("the view lives");
    }

    fn held(&self) -> Arc<Block> {
        let block = Arc::new(Block::default());
        *self.block.lock().unwrap() = Some(Arc::clone(&block));
        block
    }

    fn sequences(&self) -> Vec<u64> {
        self.model
            .lock()
            .unwrap()
            .keys()
            .map(|(_, at)| *at)
            .collect()
    }

    fn calls(&self) -> Vec<u64> {
        self.calls.lock().unwrap().clone()
    }
}

/// A policy of the run's own that counts the events it is given: what a projector that is stuck must not hold up.
#[derive(Clone, Default)]
struct Counts(Arc<watch::Sender<usize>>);

impl PolicyService for Counts {
    fn react<'a>(
        &'a self,
        request: &'a ReactRequest,
        _: Deadline,
    ) -> BoxFuture<'a, Result<ReactResponse, CodedError>> {
        let pages = request.events.as_ref().map_or(0, |b| b.pages.len());
        self.0.send_modify(|n| *n += pages);
        Box::pin(std::future::ready(Ok(ReactResponse::default())))
    }

    fn handle_refusal<'a>(
        &'a self,
        _: &'a angzarr_embedded::v1::RefusedCommand,
        _: Deadline,
    ) -> BoxFuture<'a, Result<cpb::HandleRefusalResponse, CodedError>> {
        unreachable!("it sends nothing")
    }
}

struct Rig {
    dir: TestDir,
    keys: Arc<RunDoorKeys>,
    door: Option<RunnersDoor>,
    view: View,
    views: BTreeMap<String, View>,
    app: Arc<Shop>,
    counts: Counts,
}

fn descriptor(name: &str, kind: component_descriptor::Kind) -> ComponentDescriptor {
    ComponentDescriptor {
        name: name.to_owned(),
        rules_version: "test-1".to_owned(),
        kind: Some(kind),
    }
}

#[expect(
    clippy::disallowed_methods,
    reason = "a test's App on a store of its own, in its own directory"
)]
async fn rig(name: &str) -> Rig {
    let dir = TestDir::new(name);
    let next = Arc::new(AtomicU32::new(1));
    let keys = Arc::new(RunDoorKeys::new(
        fs(),
        dir.path().join("runners"),
        Arc::new(move || Ok([u8::try_from(next.fetch_add(1, Ordering::SeqCst)).unwrap(); 32])),
        1,
    ));
    let views = new_views();
    let view = views[NAMES[0]].clone();
    let door = start_door(&keys, &views).await;
    keys.ensure_key(WORKER, RUN).expect("a key");
    let store = Arc::new(SqliteStore::over(
        connect::to_write(&dir.path().join("run.db"), &connect::Settings::default())
            .await
            .expect("a store"),
    ));
    let mut registry = Registry::new();
    run_v2::register_run(&mut registry, DefaultRun::default).expect("registered");
    let counts = Counts(Arc::new(watch::channel(0).0));
    registry
        .described_policy(
            descriptor(
                "counts",
                component_descriptor::Kind::Policy(PolicyDescriptor {
                    input_aggregates: vec!["run".to_owned()],
                    ..PolicyDescriptor::default()
                }),
            ),
            counts.clone(),
        )
        .expect("the policy");
    for name in NAMES {
        registry
            .described_projector(
                descriptor(
                    name,
                    component_descriptor::Kind::Projector(ProjectorDescriptor {
                        input_aggregates: vec!["run".to_owned()],
                    }),
                ),
                GrpcProjector::new(
                    fs(),
                    dir.path().join("runners").join(format!("{RUN}.door")),
                    WORKER,
                    name,
                ),
            )
            .expect("the projector");
    }
    let app = Arc::new(
        App::builder(store, registry, TokioTime::new())
            .spawn_on(Arc::new(TokioSpawn::current()))
            .start()
            .await
            .expect("the runner's app"),
    );
    Rig {
        dir,
        keys,
        door: Some(door),
        view,
        views,
        app,
        counts,
    }
}

fn new_views() -> BTreeMap<String, View> {
    NAMES
        .iter()
        .map(|name| ((*name).to_owned(), View::new()))
        .collect()
}

async fn start_door(keys: &Arc<RunDoorKeys>, views: &BTreeMap<String, View>) -> RunnersDoor {
    let handlers = views
        .iter()
        .map(|(name, view)| {
            let handler: Arc<dyn ProjectorService> = Arc::new(view.clone());
            (name.clone(), handler)
        })
        .collect();
    let door = open(keys.keys(), Arc::new(Silent), SystemTime::now(), |b| {
        projector_service(b, handlers)
    })
    .await
    .expect("a door");
    keys.opened(&door.endpoint(), door.cert().clone())
        .expect("records");
    door
}

impl Rig {
    /// The run's `n`th message, posted as a command of the run's own application.
    async fn post(&self, n: u8) {
        RunClient::new(Arc::clone(&self.app))
            .post_message(RunRoot::of(Uuid::from_bytes(worker_rules::run_root(RUN))))
            .items(vec![Item {
                id: format!("m{n}"),
                text: format!("message {n}"),
                urgency: Urgency::Wake,
                guidance: false,
                from: "daemon".into(),
                accepted: angzarr_embedded::Timestamp::constant(0, 0),
            }])
            .send(Uuid::from_bytes([n; 16]), LIMIT)
            .await
            .expect("the run takes the command");
    }

    /// The daemon goes away: its door closes, and what it held goes with it.
    async fn daemon_away(&mut self) {
        let door = self.door.take().expect("a door");
        door.stop_within(Duration::from_millis(100))
            .await
            .expect("stopped");
    }

    /// A daemon is back, on another port, with a handler of its own.
    async fn daemon_back(&mut self, views: BTreeMap<String, View>) {
        self.door = Some(start_door(&self.keys, &views).await);
        self.view = views[NAMES[0]].clone();
        self.views = views;
    }

    async fn close(mut self) {
        let _ = self.app.shutdown(Duration::ZERO).await;
        if let Some(door) = self.door.take() {
            let _ = door.stop_within(Duration::from_secs(1)).await;
        }
        drop(self.dir);
    }
}

/// The events of the run arrive at the daemon's handler in the order of the run's stream, each once.
#[tokio::test(flavor = "multi_thread")]
async fn the_runs_events_arrive_at_the_daemons_handler_in_order() {
    let rig = rig("projects-order").await;
    for n in 1..=5 {
        rig.post(n).await;
    }
    rig.view.until_handed(5).await;
    assert_eq!(rig.view.calls(), vec![0, 1, 2, 3, 4]);
    rig.close().await;
}

/// An event that the daemon took and whose answer was lost comes again, and shows once in the read model.
#[tokio::test(flavor = "multi_thread")]
async fn an_event_told_twice_shows_once_in_the_read_model() {
    let rig = rig("projects-twice").await;
    rig.view.lose_next_answer.store(1, Ordering::SeqCst);
    rig.post(1).await;
    rig.post(2).await;
    // The first event twice (its answer was lost), then the second.
    rig.view.until_handed(3).await;
    assert_eq!(rig.view.calls(), vec![0, 0, 1]);
    assert_eq!(rig.view.sequences(), vec![0, 1], "two rows, not three");
    rig.close().await;
}

/// A daemon that is away is waited for: what it missed is told when it is back, in order, with nothing lost and nothing told that it
/// had.
#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_is_away_is_waited_for_and_misses_nothing() {
    let mut rig = rig("projects-away").await;
    rig.post(1).await;
    rig.view.until_handed(1).await;
    rig.daemon_away().await;
    rig.post(2).await;
    rig.post(3).await;
    // The daemon is back, as a new process with nothing in memory: the position is the runner's, so it is told 1 and 2, not 0.
    rig.daemon_back(new_views()).await;
    let back = rig.view.clone();
    back.until_handed(2).await;
    assert_eq!(back.calls(), vec![1, 2]);
    rig.post(4).await;
    back.until_handed(3).await;
    assert_eq!(back.calls(), vec![1, 2, 3]);
    rig.close().await;
}

/// A handler that is stuck holds up neither the run's own policy nor its commands; when it is let go it goes on in order.
#[tokio::test(flavor = "multi_thread")]
async fn a_stuck_projector_holds_up_neither_the_runs_policies_nor_its_commands() {
    let rig = rig("projects-stuck").await;
    let held = rig.view.held();
    rig.post(1).await;
    held.reached.notified().await;
    for n in 2..=4 {
        rig.post(n).await;
    }
    // Every command was answered while the handler holds the first event, and the policy has seen all four.
    let mut counted = rig.counts.0.subscribe();
    tokio::time::timeout(LIMIT, counted.wait_for(|n| *n >= 4))
        .await
        .expect("the policy saw every event")
        .expect("the policy lives");
    assert_eq!(
        rig.view.calls(),
        vec![0],
        "only the first is with the handler"
    );
    *rig.view.block.lock().unwrap() = None;
    held.release.notify_one();
    rig.view.until_handed(4).await;
    assert_eq!(rig.view.calls(), vec![0, 1, 2, 3]);
    rig.close().await;
}

/// One projector that is held holds up neither of the others: each has its own handler and its own position in the runner.
#[tokio::test(flavor = "multi_thread")]
async fn a_held_projector_holds_up_neither_of_the_others() {
    let rig = rig("projects-own").await;
    let held = rig.views["transcript"].held();
    for n in 1..=3 {
        rig.post(n).await;
    }
    held.reached.notified().await;
    rig.views["worker-list"].until_handed(3).await;
    rig.views["inbox"].until_handed(3).await;
    assert_eq!(rig.views["worker-list"].calls(), vec![0, 1, 2]);
    assert_eq!(rig.views["inbox"].calls(), vec![0, 1, 2]);
    assert_eq!(
        rig.views["transcript"].calls(),
        vec![0],
        "held at the first"
    );
    *rig.views["transcript"].block.lock().unwrap() = None;
    held.release.notify_one();
    rig.views["transcript"].until_handed(3).await;
    assert_eq!(rig.views["transcript"].calls(), vec![0, 1, 2]);
    rig.close().await;
}

/// After the daemon is started again each projector goes on from its own position: the two that were through are told only what is new,
/// the one that was held is told everything it had not answered for.
#[tokio::test(flavor = "multi_thread")]
async fn each_projector_goes_on_from_its_own_position_after_the_daemon_restarts() {
    let mut rig = rig("projects-positions").await;
    let held = rig.views["transcript"].held();
    rig.post(1).await;
    rig.post(2).await;
    held.reached.notified().await;
    rig.views["worker-list"].until_handed(2).await;
    rig.views["inbox"].until_handed(2).await;
    rig.daemon_away().await;
    rig.post(3).await;
    rig.daemon_back(new_views()).await;
    let back = rig.views.clone();
    back["worker-list"].until_handed(1).await;
    back["inbox"].until_handed(1).await;
    back["transcript"].until_handed(3).await;
    assert_eq!(back["worker-list"].calls(), vec![2]);
    assert_eq!(back["inbox"].calls(), vec![2]);
    assert_eq!(back["transcript"].calls(), vec![0, 1, 2]);
    rig.close().await;
}

/// A call that names no projector the daemon has is refused with the door's code, and nothing is projected.
#[tokio::test(flavor = "multi_thread")]
async fn a_name_that_the_door_does_not_know_is_a_coded_refusal() {
    let rig = rig("projects-unknown").await;
    let nobody = GrpcProjector::new(
        fs(),
        rig.dir.path().join("runners").join(format!("{RUN}.door")),
        WORKER,
        "nobody",
    );
    let refused = nobody
        .project(&ProjectRequest::default(), Deadline::NONE)
        .await
        .expect_err("refused");
    assert!(
        format!("{refused:?}").contains("runner-door-unknown-projector"),
        "{refused:?}"
    );
    rig.close().await;
}
