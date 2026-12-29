//! The daemon's composition. Start-up, in the order of `next/ANGZARR.md`: the store (one file, which only the daemon opens) and a
//! pool of the same file, the registry (the worker, its alarms, the daemon's policies and reactors, the projectors, the scheduler, and
//! the run that lives in the runners' processes), the application, the alarm clock, the receiver of the runners' facts, one request
//! and its answer on the connection (a flush proves nothing), what is behind caught up, and then the notice "I serve".
//! Shutdown, the other way: the clock and the receiver and the answers end, then the application, then the pool.
//!
//! angzarr's own time is the real one (a call's limit is over the moment a test's clock moves); the alarm clock runs on ctxloom's
//! (`worker_ports::Clock`), which is the machine's, or a test home's that a scenario moves.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use angzarr_bus_nats::{CommandReceiver, CommandSender};
use angzarr_embedded::angzarr_bus::{stop, Backoff, Stop, StopHandle};
use angzarr_embedded::angzarr_ports::BoxFuture;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::catch_up_request::Scope;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::CatchUpBehind;
use angzarr_embedded::{Registry, Remote, Time, Timestamp};
use angzarr_embedded_host::{TokioSpawn, TokioTime};
use angzarr_scheduler::domain::SchedulerAggregateClient;
use angzarr_store_sqlite::sqlx::sqlite::SqliteConnectOptions;
use angzarr_store_sqlite::sqlx::SqlitePool;
use angzarr_store_sqlite::{connect, SqliteStore};
use daemon_app::answerer::Answerer;
use daemon_app::core::Core;
use daemon_app::default_watch_runner::watch;
use daemon_app::keeper::Keeper;
use daemon_app::ports::Outside;
use daemon_app::recover::recover;
use daemon_app::shop::{Handle, Shop, LIMIT};
use daemon_app::work::Work;
use daemon_app::{components, register_all};
use futures::StreamExt as _;
use tokio::task::JoinHandle;
use worker_ports::{At, Clock};

pub type Failure = Box<dyn std::error::Error + Send + Sync>;

/// What a daemon is started with.
#[derive(Clone)]
pub struct Settings {
    /// The daemon's one file: its events, its alarms and its projections.
    pub file: PathBuf,
    /// The connection to the bus, made by `worker-bus` with the one key.
    pub nats: async_nats::Client,
    pub outside: Outside,
    /// The keys of the runs and the records that carry them: `outside.door` is this same value, as the port the daemon's parts see.
    pub door: Arc<runner_door::RunDoorKeys>,
    /// The pauses before an event that is held (its target is away) is sent again. The invariant: a runner that is back waits no
    /// longer than the largest of them for what was held for it.
    pub held_retry: Backoff,
}

/// ctxloom's clock as angzarr's [`Time`]: the instant and the steady count are the clock's, and a sleep ends when the clock reaches
/// it, which a test moves by days at once. For the alarm clock only.
///
/// A sleep is `after` the alarm clock's last reading of `now`, not of the clock at the moment it begins: the alarm clock works out how
/// long it waits for an alarm from a reading, and a clock that is moved between the reading and the sleep (the alarm is set a moment
/// after the move) would otherwise be slept until a later moment than the alarm's, and nothing would look again until it moved again.
#[derive(Clone)]
pub struct ClockTime {
    clock: Arc<dyn Clock>,
    read: Arc<Mutex<Option<At>>>,
}

impl ClockTime {
    pub fn new(clock: Arc<dyn Clock>) -> ClockTime {
        ClockTime {
            clock,
            read: Arc::new(Mutex::new(None)),
        }
    }

    fn at(&self) -> Duration {
        self.clock.now().since_epoch()
    }
}

impl Time for ClockTime {
    fn sleep(&self, after: Duration) -> BoxFuture<'_, ()> {
        let read = *self.read.lock().unwrap_or_else(PoisonError::into_inner);
        let from = read.unwrap_or_else(|| self.clock.now());
        let until = from.checked_add(after).unwrap_or(from);
        self.clock.sleep_until(until)
    }

    fn now(&self) -> Timestamp {
        let now = self.clock.now();
        *self.read.lock().unwrap_or_else(PoisonError::into_inner) = Some(now);
        Timestamp::UNIX_EPOCH
            .checked_add(now.since_epoch())
            .unwrap_or(Timestamp::MAX)
    }

    fn steady(&self) -> Duration {
        self.at()
    }

    fn draw(&self) -> f64 {
        0.5
    }
}

/// A daemon that is running.
pub struct Daemon {
    pub app: Arc<Shop>,
    pub pool: SqlitePool,
    pub work: Work,
    keeper: Arc<Keeper>,
    answerer: Arc<Answerer>,
    stop: Option<StopHandle>,
    tasks: Vec<JoinHandle<()>>,
    /// The runners' door, serving: every question of a runner and, from step 3, every fact of its run.
    door: Option<runner_door::RunnersDoor>,
}

impl Daemon {
    /// The person's door: the keeper that `door-grpc` serves.
    pub fn keeper(&self) -> Arc<Keeper> {
        Arc::clone(&self.keeper)
    }

    /// The runner's door: what the runners ask over the bus, answered in this process too.
    pub fn answerer(&self) -> Arc<Answerer> {
        Arc::clone(&self.answerer)
    }

    /// Starts the daemon, and answers when it serves.
    #[expect(
        clippy::disallowed_methods,
        reason = "the daemon's composition: the one place that opens the store and hosts the application"
    )]
    pub async fn start(settings: Settings) -> Result<Daemon, Failure> {
        // The keys of the runs that lived when the last daemon ended: its runs' runners go on, and ask this daemon with them.
        settings.door.restore();
        let connections = connect::to_write(&settings.file, &connect::Settings::default()).await?;
        let store = Arc::new(SqliteStore::over(connections));
        let pool =
            SqlitePool::connect_with(SqliteConnectOptions::new().filename(&settings.file)).await?;
        worker_list::create(&pool).await?;
        Core::create(&pool).await?;
        let handle = Handle::default();
        let work = Work::new(handle.clone(), settings.outside.clone());

        let mut registry = Registry::new();
        register_all(&mut registry, &work, &pool)?;
        // The run lives in the runners' processes; the real time, since a call's limit is over the moment a clock that jumps does.
        let sender = CommandSender::new(settings.nats.clone(), Arc::new(TokioTime::new()));
        registry.remote("run", Remote::new(sender).limit(LIMIT))?;
        let alarms = angzarr_scheduler::register(&mut registry, pool.clone()).await?;

        // What angzarr marks as an alert (an event held with its alert, a dead letter, a suspended handler) is a line of the daemon's log:
        // the listener only writes that line, it never blocks angzarr and never writes to the store.
        let log = Arc::clone(&settings.outside.log);
        let app: Arc<Shop> = Arc::new(
            Shop::builder(Arc::clone(&store), registry, TokioTime::new())
                .spawn_on(Arc::new(TokioSpawn::current()))
                .retry_on(settings.held_retry)
                .on_serve_report(alerts::listener(move |line| log.line(line)))
                .start()
                .await?,
        );
        handle.fill(Arc::clone(&app));
        // A run that ended while no daemon was there to say so has no key. Whether a run lives is read from its worker's own record, the
        // truth: the list is a projection, and a run that was wished and not yet projected lives all the same (and a key that is taken
        // from a run that lives leaves its runner unable to ask anything). A record that cannot be read leaves the key where it is.
        {
            use worker_ports::RunDoor as _;
            for (worker, run) in settings.door.runs() {
                if let Ok(facts) = work.facts(&worker).await {
                    if facts.ended.contains(&run) || !facts.wished.contains(&run) {
                        settings.door.revoke(&run);
                    }
                }
            }
            settings.door.sweep_records();
        }

        let (stop_all, stopped) = stop();
        let mut tasks = Vec::new();
        let clock = alarms.clock(
            SchedulerAggregateClient::new(Arc::clone(&app)),
            ClockTime::new(Arc::clone(&settings.outside.clock)),
        );
        tasks.push(tokio::spawn(clock.run(stopped.clone(), |e| {
            eprintln!("alarm clock: {e}");
        })));
        tasks.push(receive(&settings.nats, &app, &stopped).await?);
        ping(&settings.nats).await?;

        catch_up(&app, &work).await;
        for row in worker_list::list(&pool).await? {
            // A runner that was there when the daemon was killed: its lock is waited for again.
            if row.live && row.connected {
                watch(&work, row.run.clone());
            }
        }

        // What a kill lost of the work of the outside world is done again, before the runners are answered.
        recover(&work, &pool).await;

        let core = Core::new(handle, pool.clone(), work.clone());
        let keeper = Arc::new(Keeper::new(core.clone()));
        let answerer = Arc::new(Answerer::new(core));
        // The door's address and certificate are new at each start: they are written into the records of the runs that live, which
        // their runners read anew at each attempt.
        let door = runner_door::open(
            settings.door.keys(),
            Arc::clone(&answerer) as _,
            std::time::SystemTime::now(),
            |door| door,
        )
        .await?;
        settings
            .door
            .opened(&door.endpoint(), door.cert().clone())?;
        Ok(Daemon {
            app,
            pool,
            work,
            keeper,
            answerer,
            stop: Some(stop_all),
            tasks,
            door: Some(door),
        })
    }

    /// Ends in the order of the start, backwards: what takes work in, then the application, then the pool.
    pub async fn shutdown(mut self, within: Duration) {
        if let Some(stop_all) = self.stop.take() {
            stop_all.fire();
        }
        if let Some(door) = self.door.take() {
            let _ = door.stop_within(Duration::from_secs(1)).await;
        }
        for task in std::mem::take(&mut self.tasks) {
            let _ = task.await;
        }
        let _ = self.app.shutdown(within).await;
        self.pool.close().await;
    }

    /// What a crash is, in a process: the tasks stop where they are and nothing is closed in order. The file is as it is.
    pub fn crash(mut self) {
        for task in std::mem::take(&mut self.tasks) {
            task.abort();
        }
        drop(self.door.take());
        drop(self.stop.take());
    }
}

/// The receiver of the facts that the runners send to the workers of this daemon.
async fn receive(
    nats: &async_nats::Client,
    app: &Arc<Shop>,
    stopped: &Stop,
) -> Result<JoinHandle<()>, Failure> {
    let commands = CommandReceiver::new(nats.clone(), Arc::clone(app))
        .aggregate("worker")
        .await?;
    let stopped = stopped.clone();
    Ok(tokio::spawn(async move {
        commands.serve(async move { stopped.fired().await }).await;
    }))
}

/// Everything that was recorded and not handled when the daemon was killed is handled now: each component of its own, and the
/// alarms' policy, polled to the end.
async fn catch_up(app: &Arc<Shop>, work: &Work) {
    for component in components() {
        let behind = Scope::Behind(CatchUpBehind { aggregate: None });
        match app.catch_up(&(), component, behind).await {
            Ok(mut caught) => {
                while let Some(one) = caught.next().await {
                    if let Err(why) = one {
                        work.log(&format!("catching up {component} failed"), why);
                    }
                }
            }
            Err(why) => work.log(&format!("catching up {component} could not begin"), why),
        }
    }
}

/// One request and its answer on `nats`, which a second subscription of this connection answers: the server has taken what was
/// subscribed before it, which a flush does not prove.
pub async fn ping(nats: &async_nats::Client) -> Result<(), Failure> {
    let subject = format!("ctxloom.next.daemon.ping.{}", std::process::id());
    let mut asked = nats.subscribe(subject.clone()).await?;
    let answering = nats.clone();
    let answer = tokio::spawn(async move {
        if let Some(message) = asked.next().await {
            if let Some(reply) = message.reply {
                let _ = answering.publish(reply, "".into()).await;
            }
        }
    });
    tokio::time::timeout(Duration::from_secs(5), nats.request(subject, "".into())).await??;
    answer.await?;
    Ok(())
}

/// Until the bus answers a request: a bus that is away is not the end of the daemon, it waits. [inferred] It asks again a second after
/// each failure; nothing in the client tells when a connection that never was is made.
pub async fn wait_for_bus(nats: &async_nats::Client) {
    while ping(nats).await.is_err() {
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// A moment of the daemon's own clock, for the tests that move it.
pub fn at(seconds: u64) -> At {
    At::from_unix(Duration::from_secs(seconds))
}
