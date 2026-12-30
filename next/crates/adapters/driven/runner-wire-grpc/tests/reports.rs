//! A runner's reports through angzarr's `Record` over the runners' door: the runner's own application sends its worker's facts by
//! `GrpcReports`, which finds the daemon by the record of its run at each attempt. A report is recorded once; a daemon that is away is
//! waited for and not given up on; a daemon started again on another port is found; a report above 4 MiB crosses.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use angzarr_coordinator::{Exposure, Reach};
use angzarr_embedded::{Registry, Remote, Spawn, Time};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_embedded_serve::{edge, reads, ServedApp};
use angzarr_store_sqlite::{connect, SqliteStore};
use runner_door::{angzarr_services, open, RunDoorKeys, RunGate, RunnersDoor};
use runner_wire::{DaemonAnswers, Refusal, Who};
use runner_wire_grpc::GrpcReports;
use test_dir::TestDir;
use worker::domain::{WorkerClient, WorkerEvent};
use worker_ports::RunDoor as _;

const WORKER: &str = "amber-quiet-heron";
const RUN: &str = "amber-quiet-heron.1";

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

fn fs() -> Arc<dyn file_system::Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).expect("a file system"))
}

type Shop = App<Arc<SqliteStore>>;

/// The daemon's command half, with its answer lost for the first `lose` facts: the fact is recorded, and the runner is told nothing but
/// that the call did not come back, as when the daemon is killed after recording and before answering.
struct Forgetful<C> {
    inner: C,
    lose: std::sync::atomic::AtomicUsize,
    /// How many answers were lost.
    lost: Arc<std::sync::atomic::AtomicUsize>,
}

impl<C: angzarr_coordinator::Served> angzarr_coordinator::Served for Forgetful<C> {
    fn exposure(&self) -> &Exposure {
        self.inner.exposure()
    }
}

impl<C: angzarr_coordinator::Commands<Failure = angzarr_embedded::CodedError>>
    angzarr_coordinator::Commands for Forgetful<C>
{
    type Failure = angzarr_embedded::CodedError;

    fn unknown_aggregate(&self, aggregate: &str) -> angzarr_embedded::CodedError {
        self.inner.unknown_aggregate(aggregate)
    }

    fn handle<'a>(
        &'a self,
        book: angzarr_embedded::v1::CommandBook,
    ) -> angzarr_embedded::BoxFuture<
        'a,
        Result<angzarr_coordinator::angzarr_coordinator_base::Answer, angzarr_embedded::CodedError>,
    > {
        self.inner.handle(book)
    }

    fn record<'a>(
        &'a self,
        book: angzarr_embedded::v1::ReferenceBook,
    ) -> angzarr_embedded::BoxFuture<
        'a,
        Result<
            angzarr_coordinator::angzarr_coordinator_base::Answered,
            angzarr_embedded::CodedError,
        >,
    > {
        Box::pin(async move {
            let recorded = self.inner.record(book).await;
            let lost = self
                .lose
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok();
            match (recorded, lost) {
                (Ok(_), true) => {
                    self.lost.fetch_add(1, Ordering::SeqCst);
                    Err(angzarr_proto_status::call::unavailable(
                        "worker",
                        angzarr_proto_status::call::TRANSPORT,
                    ))
                }
                (other, _) => other,
            }
        })
    }
}

/// The daemon's side: its application with the worker, opened, and its door, served over the worker's keys.
struct Daemon {
    app: Arc<Shop>,
    keys: Arc<RunDoorKeys>,
    door: Option<RunnersDoor>,
    store: Arc<SqliteStore>,
    /// How many answers of the next door are lost.
    lose: usize,
    lost: Arc<std::sync::atomic::AtomicUsize>,
}

impl Daemon {
    #[expect(
        clippy::disallowed_methods,
        reason = "a test's App on a store of its own, in its own directory"
    )]
    async fn start(dir: &TestDir) -> Daemon {
        let store = Arc::new(SqliteStore::over(
            connect::to_write(&dir.path().join("daemon.db"), &connect::Settings::default())
                .await
                .expect("a store"),
        ));
        let mut registry = Registry::new();
        worker::register(&mut registry).expect("the worker");
        let app = Arc::new(
            App::builder(Arc::clone(&store), registry, TokioTime::new())
                .spawn_on(Arc::new(TokioSpawn::current()))
                .exposed(Exposure::new([("worker", Reach::Loopback)]))
                .start()
                .await
                .expect("the app"),
        );
        let next = Arc::new(AtomicU32::new(1));
        let keys = Arc::new(RunDoorKeys::new(
            fs(),
            dir.path().join("runners"),
            Arc::new(move || {
                let mut key = [3u8; 32];
                key[..4].copy_from_slice(&next.fetch_add(1, Ordering::SeqCst).to_be_bytes());
                Ok(key)
            }),
            1,
        ));
        let mut daemon = Daemon {
            app,
            keys,
            door: None,
            store,
            lose: 0,
            lost: Arc::default(),
        };
        daemon.open_door().await;
        daemon
    }

    async fn open_door(&mut self) {
        let spawn: Arc<dyn Spawn> = Arc::new(TokioSpawn::current());
        let time: Arc<dyn Time> = Arc::new(TokioTime::new());
        let served = edge(
            Forgetful {
                inner: ServedApp::new(Arc::clone(&self.app)),
                lose: std::sync::atomic::AtomicUsize::new(self.lose),
                lost: Arc::clone(&self.lost),
            },
            reads(
                Arc::clone(&self.store),
                self.app.exposure().clone(),
                &self.app,
            ),
            RunGate(self.keys.keys()),
            spawn,
            time,
        );
        let door = open(self.keys.keys(), Arc::new(Silent), SystemTime::now(), |b| {
            angzarr_services(b, served)
        })
        .await
        .expect("the door");
        self.keys
            .opened(&door.endpoint(), door.cert().clone())
            .expect("the records");
        self.door = Some(door);
    }

    async fn close_door(&mut self) {
        if let Some(door) = self.door.take() {
            door.stop_within(Duration::from_secs(1))
                .await
                .expect("stopped");
        }
    }

    /// The worker, opened as a child with its first run, as the daemon does it.
    async fn open_worker(&self) {
        use angzarr_embedded::markup::AggregateRoot as _;
        use words::domain::{Loadout, Text, Way};
        use worker::domain::{Kind, Made, Times, WorkerRoot, Worktree, WorktreeRecord};
        let secs = angzarr_embedded::SignedDuration::from_secs;
        let sent = WorkerClient::new(Arc::clone(&self.app))
            .open_worker(WorkerRoot::of(angzarr_embedded::v1::Uuid::from_bytes(
                worker_rules::worker_root(WORKER),
            )))
            .name(WORKER)
            .kind(Kind::Child)
            .orchestrator("brisk-copper-moth")
            .loadout(Loadout {
                role: "worker".into(),
                program: "claude".into(),
                place: "host".into(),
                prompts_on: true,
                ways: vec![Way::Wake],
                ..Loadout::default()
            })
            .task(Text {
                id: "t1".into(),
                text: "hello".into(),
                way: Way::Wake,
                from: "brisk-copper-moth".into(),
                retry: false,
            })
            .title("a task")
            .worktree(Worktree {
                record: WorktreeRecord::Made(Made {
                    folder: "/work".into(),
                    branch: "worker/x".into(),
                    first_commit: "abc".into(),
                    left_out: vec![],
                }),
            })
            .role_found(true)
            .prompts_off_allowed(false)
            .times(Times {
                first_wait: secs(5),
                longest_wait: secs(60),
                give_up_after: secs(3600),
            })
            .send(
                angzarr_embedded::v1::Uuid::from_bytes([7; 16]),
                Duration::from_secs(10),
            )
            .await
            .expect("the worker opens");
        assert!(sent.accepted().is_some());
        self.keys.ensure_key(WORKER, RUN).expect("the key");
    }

    async fn events(&self) -> Vec<String> {
        use angzarr_embedded::angzarr_router::page_event;
        use angzarr_embedded::Payload as _;
        let cover = angzarr_embedded::v1::Cover {
            aggregate: "worker".to_owned(),
            root: Some(angzarr_embedded::v1::Uuid {
                value: worker_rules::worker_root(WORKER).to_vec().into(),
            }),
            edition: None,
        };
        self.app
            .events(&cover)
            .await
            .unwrap_or_default()
            .iter()
            .filter_map(page_event)
            .filter_map(|any| WorkerEvent::from_any(any).ok())
            .map(|e| format!("{e:?}").split('(').next().unwrap_or("").to_owned())
            .collect()
    }
}

/// The runner's own application: the worker is another process's, reached by `reports`.
async fn runner(dir: &TestDir, record: PathBuf) -> Arc<Shop> {
    let store = Arc::new(SqliteStore::over(
        connect::to_write(&dir.path().join("runner.db"), &connect::Settings::default())
            .await
            .expect("a store"),
    ));
    let mut registry = Registry::new();
    registry
        .remote(
            "worker",
            Remote::new(GrpcReports::new(fs(), record, WORKER)).limit(Duration::from_secs(10)),
        )
        .expect("the worker is remote");
    #[expect(
        clippy::disallowed_methods,
        reason = "a test's App on a store of its own, in its own directory"
    )]
    let app = App::builder(store, registry, TokioTime::new())
        .spawn_on(Arc::new(TokioSpawn::current()))
        .start()
        .await
        .expect("the runner's app");
    Arc::new(app)
}

async fn say_connected(app: &Arc<Shop>, id: &str) -> Result<(), String> {
    use angzarr_embedded::markup::AggregateRoot as _;
    WorkerClient::new(Arc::clone(app))
        .record_runner_connected(worker::domain::WorkerRoot::of(
            angzarr_embedded::v1::Uuid::from_bytes(worker_rules::worker_root(WORKER)),
        ))
        .run(RUN)
        .protocol(1)
        .pid(7)
        .at(angzarr_embedded::Timestamp::UNIX_EPOCH)
        .send(id, Duration::from_secs(10))
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn record_of(dir: &TestDir) -> PathBuf {
    dir.path().join("runners").join(format!("{RUN}.door"))
}

fn count(events: &[String], name: &str) -> usize {
    events.iter().filter(|e| *e == name).count()
}

/// A report is recorded once, however often it is told under its id.
#[tokio::test(flavor = "multi_thread")]
async fn a_report_told_twice_under_its_id_is_recorded_once() {
    let dir = TestDir::new("reports-once");
    let mut daemon = Daemon::start(&dir).await;
    daemon.open_worker().await;
    let app = runner(&dir, record_of(&dir)).await;
    say_connected(&app, "connected-1").await.expect("told");
    say_connected(&app, "connected-1")
        .await
        .expect("told again");
    assert_eq!(count(&daemon.events().await, "RunnerConnected"), 1);
    daemon.close_door().await;
}

/// A daemon that is away is no failure of the report: a direct call fails at once, as a call that did not arrive does (the kind that its
/// caller sends again under the same id, and that angzarr holds and tries again for a policy's), and nothing is recorded. When the daemon
/// is back, on another port and with another certificate, the same runner is answered by it, and the report is recorded, once.
#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_is_away_fails_a_call_as_one_that_did_not_arrive_and_is_found_again_on_another_port(
) {
    let dir = TestDir::new("reports-away");
    let mut daemon = Daemon::start(&dir).await;
    daemon.open_worker().await;
    let app = runner(&dir, record_of(&dir)).await;
    daemon.close_door().await;
    let away = say_connected(&app, "connected-away")
        .await
        .expect_err("nobody answers");
    assert!(away.contains("HANDLER_UNAVAILABLE"), "{away}");
    assert_eq!(count(&daemon.events().await, "RunnerConnected"), 0);
    let before = fs().read(&record_of(&dir)).expect("the record");
    daemon.open_door().await;
    assert_ne!(
        fs().read(&record_of(&dir)).expect("the record"),
        before,
        "another address"
    );
    say_connected(&app, "connected-away")
        .await
        .expect("told when the daemon is back");
    say_connected(&app, "connected-away")
        .await
        .expect("and again");
    assert_eq!(count(&daemon.events().await, "RunnerConnected"), 1);
    daemon.close_door().await;
}

/// A report above 4 MiB is recorded: the limit is set on the client as on the service.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_of_more_than_four_mebibytes_is_recorded() {
    use angzarr_embedded::markup::AggregateRoot as _;
    let dir = TestDir::new("reports-big");
    let mut daemon = Daemon::start(&dir).await;
    daemon.open_worker().await;
    let app = runner(&dir, record_of(&dir)).await;
    say_connected(&app, "connected-big").await.expect("told");
    let sent = WorkerClient::new(Arc::clone(&app))
        .record_turn_done(worker::domain::WorkerRoot::of(
            angzarr_embedded::v1::Uuid::from_bytes(worker_rules::worker_root(WORKER)),
        ))
        .run(RUN)
        .messages(Vec::new())
        .how(words::domain::TurnEnd::Answered)
        .text("x".repeat(5 * 1024 * 1024))
        .turn(1)
        .pieces(0)
        .send("turn-big", Duration::from_secs(10))
        .await;
    assert!(sent.is_ok(), "{:?}", sent.err());
    daemon.close_door().await;
}

/// The daemon is killed after it recorded a report and before it answered: the runner, which repeats under the same id, finds the fact
/// recorded once; the reports that follow are recorded in the order they were told, each once, and nothing is lost.
#[tokio::test(flavor = "multi_thread")]
async fn a_report_recorded_and_not_answered_is_recorded_once_and_the_order_stands() {
    use angzarr_embedded::markup::AggregateRoot as _;
    let dir = TestDir::new("reports-unanswered");
    let mut daemon = Daemon::start(&dir).await;
    daemon.open_worker().await;
    // The next door loses the answer of the first fact that it records.
    daemon.close_door().await;
    daemon.lose = 1;
    daemon.open_door().await;
    let app = runner(&dir, record_of(&dir)).await;
    // The answer is lost (angzarr itself may repeat the call under its id, or the caller does); the fact is there once.
    let _ = say_connected(&app, "connected-1").await;
    assert_eq!(daemon.lost.load(Ordering::SeqCst), 1, "an answer was lost");
    assert_eq!(count(&daemon.events().await, "RunnerConnected"), 1);
    // The runner tells it again, and the next report after it.
    say_connected(&app, "connected-1")
        .await
        .expect("told again");
    let handed = WorkerClient::new(Arc::clone(&app))
        .record_handed_over(worker::domain::WorkerRoot::of(
            angzarr_embedded::v1::Uuid::from_bytes(worker_rules::worker_root(WORKER)),
        ))
        .run(RUN)
        .message("t1")
        .send("handed-1", Duration::from_secs(10))
        .await;
    assert!(handed.is_ok(), "{:?}", handed.err());
    let events = daemon.events().await;
    assert_eq!(count(&events, "RunnerConnected"), 1, "{events:?}");
    let connected = events
        .iter()
        .position(|e| e == "RunnerConnected")
        .expect("connected");
    let handed = events
        .iter()
        .position(|e| e == "HandedOver")
        .expect("handed over");
    assert!(connected < handed, "in order: {events:?}");
    daemon.close_door().await;
}
