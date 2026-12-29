//! One process of the spike's program on angzarr: a daemon (the worker, a policy that sends to the run in
//! another process, an alarm by the scheduler) or a runner (the run, its reactor and its projector, and the
//! command receiver). Each is an App on a SQLite file of its own, over the one NATS of the test.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    clippy::too_many_lines,
    reason = "a spike's program is files, processes and a clock; it is removed again when `run` exists"
)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError};
use std::time::Duration;

use angzarr_bus_nats::{CommandReceiver, CommandSender};
use angzarr_embedded::angzarr_bus::stop;
use angzarr_embedded::angzarr_ports::BoxFuture;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::catch_up_request::Scope;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::{
    replay_dead_letters_request::Which, replayed_dead_letter, CatchUpBehind, ListDeadLettersRequest,
};
use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Registry, Remote, Time, Timestamp};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_scheduler::domain::SchedulerAggregateClient;
use angzarr_store_sqlite::sqlx::sqlite::SqliteConnectOptions;
use angzarr_store_sqlite::sqlx::{self, Row as _, SqlitePool};
use angzarr_store_sqlite::{connect, SqliteStore};
use bearer_token::Token;
use file_system::{Fs, Os};
use pin_proof::default_feeder::{Agent, DefaultFeeder};
use pin_proof::default_run::DefaultRun;
use pin_proof::default_run_list::{DefaultRunList, CREATE};
use pin_proof::default_run_to_worker::DefaultRunToWorker;
use pin_proof::default_to_run::DefaultToRun;
use pin_proof::default_worker::DefaultWorker;
use pin_proof::domain::{RunClient, RunRoot, WorkerClient, WorkerRoot};
use pin_proof_alarm::default_worker_alarm::DefaultWorkerAlarm;
use tokio::io::{AsyncBufReadExt as _, BufReader};
use worker_bus::{client_options, KeyFile, Keys as _};
use worker_ports::Clock as _;
use worker_test_support::SharedClock;

/// Which part of the program a process is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Daemon,
    Runner,
}

/// What a process is started with.
#[derive(Clone, Debug)]
pub struct Settings {
    pub role: Role,
    pub dir: PathBuf,
    pub nats: String,
    pub key_file: PathBuf,
    /// The home of the shared test clock; the alarms' clock is on it. Without one, on the real time.
    pub clock_home: Option<PathBuf>,
    /// The App itself on the test clock too, which is what a program must NOT do.
    pub app_on_test_clock: bool,
    /// `AppBuilder::put_back_after`, in milliseconds.
    pub put_back_after_ms: Option<u64>,
    /// The limit of a call to the run in another process, in milliseconds.
    pub limit_ms: u64,
    /// Only the aggregates (and the scheduler): no policy, reactor or projector runs in it, as in a process that crashed
    /// after an event was recorded and before its handlers ran.
    pub aggregates_only: bool,
    /// A handler of this process whose handling never ends, so that the process can be killed in the middle of it: `feeder`,
    /// `list` or `policy`; `feeder-fails` makes the feeder's act fail for good (a dead letter). Its entry in the outbox is saved with the event, and nothing is handled.
    pub stall: Option<String>,
}

/// The shared test clock as angzarr's [`Time`]: the instant and the steady count are the test clock's, and a
/// sleep ends when the test clock reaches it, which a test moves by days at once.
#[derive(Clone)]
pub struct TestClockTime(SharedClock);

impl TestClockTime {
    fn at(&self) -> Duration {
        self.0.now().since_epoch()
    }
}

impl Time for TestClockTime {
    fn sleep(&self, after: Duration) -> BoxFuture<'_, ()> {
        let until = self.0.now().checked_add(after).unwrap_or(self.0.now());
        Box::pin(self.0.sleep_until(until))
    }

    fn now(&self) -> Timestamp {
        Timestamp::UNIX_EPOCH
            .checked_add(self.at())
            .unwrap_or(Timestamp::MAX)
    }

    fn steady(&self) -> Duration {
        self.at()
    }

    fn draw(&self) -> f64 {
        0.5
    }
}

/// One of the two, as the process was told.
#[derive(Clone)]
pub enum Chosen {
    Real(TokioTime),
    Test(TestClockTime),
}

impl Time for Chosen {
    fn sleep(&self, after: Duration) -> BoxFuture<'_, ()> {
        match self {
            Chosen::Real(t) => t.sleep(after),
            Chosen::Test(t) => t.sleep(after),
        }
    }

    fn now(&self) -> Timestamp {
        match self {
            Chosen::Real(t) => t.now(),
            Chosen::Test(t) => t.now(),
        }
    }

    fn steady(&self) -> Duration {
        match self {
            Chosen::Real(t) => t.steady(),
            Chosen::Test(t) => t.steady(),
        }
    }

    fn draw(&self) -> f64 {
        0.5
    }
}

type Shop = App<Arc<SqliteStore>>;

/// A 16-byte id from a name: the same name, the same id.
pub fn id16(text: &str) -> [u8; 16] {
    let mut id = [0_u8; 16];
    for (at, byte) in text.bytes().enumerate() {
        id[at % 16] ^= byte.wrapping_add(u8::try_from(at % 251).unwrap_or(0));
    }
    id
}

fn cover(aggregate: &str, name: &str) -> Cover {
    Cover {
        aggregate: aggregate.to_string(),
        root: Some(Uuid::from_bytes(id16(name))),
        edition: None,
    }
}

/// The names of the events of a stream, in order.
async fn event_names(app: &Shop, aggregate: &str, name: &str) -> String {
    let pages = app.events(&cover(aggregate, name)).await;
    let pages = pages.map_or_else(
        |e| vec![format!("ERR {e}")],
        |pages| {
            pages
                .iter()
                .filter_map(angzarr_embedded::angzarr_router::page_event)
                .map(|any| {
                    let full = angzarr_embedded::type_name(&any.type_url);
                    full.rsplit('.').next().unwrap_or(full).to_string()
                })
                .collect()
        },
    );
    pages.join(",")
}

async fn open_store(
    file: &Path,
) -> Result<(Arc<SqliteStore>, SqlitePool), Box<dyn std::error::Error>> {
    let connections = connect::to_write(file, &connect::Settings::default()).await?;
    let store = Arc::new(SqliteStore::over(connections));
    let pool = SqlitePool::connect_with(SqliteConnectOptions::new().filename(file)).await?;
    Ok((store, pool))
}

fn say(line: &str) {
    println!("{line}");
}

/// Runs the process until `quit` or the end of its input.
pub async fn run(s: Settings) -> Result<(), Box<dyn std::error::Error>> {
    let fs: Arc<dyn Fs> = Arc::new(Os::new(os::host(), Path::new("/"))?);
    let key: Token = KeyFile::new(Arc::clone(&fs), &s.key_file).shared()?;
    let nats = client_options(&key).connect(&s.nats).await?;

    let real = Chosen::Real(TokioTime::new());
    let test = match &s.clock_home {
        Some(home) => Some(Chosen::Test(TestClockTime(SharedClock::open(home)?))),
        None => None,
    };
    // The App: the real time, for the calls' limits. The alarms' clock: the test clock.
    let app_time = match (&test, s.app_on_test_clock) {
        (Some(test), true) => test.clone(),
        _ => real.clone(),
    };
    let alarm_time = test.clone().unwrap_or_else(|| real.clone());

    let begun = std::time::Instant::now();
    let (store, pool) = open_store(&s.dir.join(format!("{:?}.db", s.role))).await?;
    say(&format!("opened-store-ms: {}", begun.elapsed().as_millis()));
    let mut registry = Registry::new();
    let agent: Agent = Arc::default();
    let alarms = match s.role {
        Role::Daemon => {
            pin_proof::register_worker(&mut registry, DefaultWorker::default)?;
            if !s.aggregates_only {
                pin_proof::register_to_run(
                    &mut registry,
                    DefaultToRun {
                        stall: s.stall.as_deref() == Some("policy"),
                    },
                )?;
                pin_proof_alarm::register_worker_alarm(&mut registry, DefaultWorkerAlarm)?;
            }
            let sender = CommandSender::new(nats.clone(), Arc::new(app_time.clone()));
            let limit = Duration::from_millis(s.limit_ms);
            registry.remote("run", Remote::new(sender).limit(limit))?;
            Some(angzarr_scheduler::register(&mut registry, pool.clone()).await?)
        }
        Role::Runner => {
            sqlx::query(CREATE).execute(&pool).await?;
            pin_proof::register_run(&mut registry, DefaultRun::default)?;
            if !s.aggregates_only {
                pin_proof::register_run_to_worker(&mut registry, DefaultRunToWorker)?;
                let sender = CommandSender::new(nats.clone(), Arc::new(app_time.clone()));
                let limit = Duration::from_millis(s.limit_ms);
                registry.remote("worker", Remote::new(sender).limit(limit))?;
                pin_proof::register_feeder(
                    &mut registry,
                    DefaultFeeder {
                        agent: Arc::clone(&agent),
                        stall: s.stall.as_deref() == Some("feeder"),
                        fail: s.stall.as_deref() == Some("feeder-fails"),
                    },
                )?;
                pin_proof::register_run_list(
                    &mut registry,
                    DefaultRunList {
                        pool: Some(pool.clone()),
                        stall: s.stall.as_deref() == Some("list"),
                    },
                )?;
            }
            None
        }
    };
    // What angzarr marks as an alert is kept, and `alert` says the first when it is there (a wait on a notice, no polling).
    let told = Arc::new(Told::default());
    let hearing = Arc::clone(&told);
    let mut builder = App::builder(Arc::clone(&store), registry, app_time)
        .spawn_on(Arc::new(TokioSpawn::current()))
        .on_serve_report(move |report| {
            if let Some(line) = alerts::line(report) {
                eprintln!("alert: {line}");
                hearing
                    .lines
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(line);
                hearing.notice.notify_waiters();
            }
        });
    if let Some(ms) = s.put_back_after_ms {
        builder = builder.put_back_after(Duration::from_millis(ms));
    }
    let app: Arc<Shop> = Arc::new(builder.start().await?);

    say(&format!("app-started-ms: {}", begun.elapsed().as_millis()));
    let (stop_all, stopped) = stop();
    let mut tasks = Vec::new();
    if let Some(alarms) = &alarms {
        let clock = alarms.clock(SchedulerAggregateClient::new(Arc::clone(&app)), alarm_time);
        let stopped = stopped.clone();
        tasks.push(tokio::spawn(
            clock.run(stopped, |e| eprintln!("alarm clock: {e}")),
        ));
    }
    // What each process has the streams of, it listens for.
    let has = match s.role {
        Role::Runner => "run",
        Role::Daemon => "worker",
    };
    {
        let commands = CommandReceiver::new(nats.clone(), Arc::clone(&app))
            .aggregate(has)
            .await?;
        let stopped = stopped.clone();
        tasks.push(tokio::spawn(
            commands.serve(async move { stopped.fired().await }),
        ));
    }
    // Ready is what a request and its answer on this connection prove: the server has taken what was
    // subscribed before it. A flush proves nothing.
    ping(&nats).await?;
    say("ready");

    let mut lines = BufReader::new(tokio::io::stdin()).lines();
    let ctx = Ctx {
        app: Arc::clone(&app),
        pool: pool.clone(),
        agent,
        told,
    };
    while let Ok(Some(line)) = lines.next_line().await {
        let words: Vec<&str> = line.split_whitespace().collect();
        match ctx.command(&words).await? {
            Some(said) => say(&said),
            None => break,
        }
    }

    // The clock and the receiver first, then the application.
    stop_all.fire();
    for task in tasks {
        task.await?;
    }
    app.shutdown(Duration::ZERO).await;
    Ok(())
}

/// What a command line works on.
struct Ctx {
    app: Arc<Shop>,
    pool: SqlitePool,
    agent: Agent,
    told: Arc<Told>,
}

/// The alerts that the App told.
#[derive(Default)]
struct Told {
    lines: std::sync::Mutex<Vec<String>>,
    notice: tokio::sync::Notify,
}

impl Told {
    /// The first alert, when there is one.
    async fn first(&self) -> String {
        loop {
            let noticed = self.notice.notified();
            tokio::pin!(noticed);
            // Enabled before the look, so that a notice between the look and the wait is not lost.
            noticed.as_mut().enable();
            if let Some(first) = self
                .lines
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .first()
            {
                return first.clone();
            }
            noticed.await;
        }
    }
}

type Said = Result<Option<String>, Box<dyn std::error::Error>>;

fn answer(sent: Result<impl Sized, impl std::fmt::Display>) -> String {
    sent.map_or_else(|e| format!("ERR {e}"), |_| "ok".to_string())
}

impl Ctx {
    /// What the command says in answer; none for `quit`.
    async fn command(&self, words: &[&str]) -> Said {
        let said = match words {
            ["quit"] => return Ok(None),
            ["events", aggregate, name] => {
                let names = event_names(&self.app, aggregate, name).await;
                format!("events {aggregate} {name}: {names}")
            }
            ["open", name, secs] => self.open(name, secs.parse()?).await,
            ["post", run, id, text] => self.post(run, id, text).await,
            ["quiet"] => {
                self.app.quiet().await;
                "quiet".to_string()
            }
            ["alert"] => format!("alert: {}", self.told.first().await),
            ["list"] => format!("list: {}", self.list().await?.join(",")),
            ["alarms"] => format!("alarms: {}", self.alarms().await?.join(",")),
            ["agent"] => {
                let given = self.agent.lock().unwrap_or_else(PoisonError::into_inner);
                format!("agent: {}", given.join(","))
            }
            ["dead-letters"] => format!("dead-letters: {}", self.dead_letters().await),
            ["put-back", handler] => {
                format!("put-back: {}", self.put_back(handler).await.join(","))
            }
            ["catch-up", component] => format!(
                "catch-up {component}: {}",
                self.catch_up(component).await.join(",")
            ),
            other => format!("unknown {other:?}"),
        };
        Ok(Some(said))
    }

    async fn open(&self, name: &str, stop_secs: i64) -> String {
        let sent = WorkerClient::new(Arc::clone(&self.app))
            .open(WorkerRoot::of(Uuid::from_bytes(id16(name))))
            .name(name)
            .stop_by(Timestamp::constant(stop_secs, 0))
            .send(
                Uuid::from_bytes(id16(&format!("open-{name}"))),
                Duration::from_secs(10),
            )
            .await;
        format!("answer open {name}: {}", answer(sent))
    }

    async fn post(&self, run: &str, id: &str, text: &str) -> String {
        let sent = RunClient::new(Arc::clone(&self.app))
            .post(RunRoot::of(Uuid::from_bytes(id16(run))))
            .text(text)
            .send(
                Uuid::from_bytes(id16(&format!("post-{id}"))),
                Duration::from_secs(10),
            )
            .await;
        format!("answer post {id}: {}", answer(sent))
    }

    async fn list(&self) -> Result<Vec<String>, sqlx::Error> {
        let rows = sqlx::query("SELECT sequence, kind, text FROM run_list ORDER BY root, sequence")
            .fetch_all(&self.pool)
            .await?;
        Ok(rows
            .iter()
            .map(|r| {
                let (sequence, kind, text): (i64, String, String) = (r.get(0), r.get(1), r.get(2));
                format!("{sequence}:{kind}:{text}")
            })
            .collect())
    }

    async fn alarms(&self) -> Result<Vec<String>, sqlx::Error> {
        sqlx::query_scalar("SELECT alarm_id FROM \"projector-scheduler-list\"")
            .fetch_all(&self.pool)
            .await
    }

    async fn dead_letters(&self) -> String {
        let listed = self
            .app
            .dead_letters(&(), &ListDeadLettersRequest::default())
            .await;
        listed.map_or_else(|e| format!("ERR {e}"), |l| l.dead_letters.len().to_string())
    }

    async fn put_back(&self, handler: &str) -> Vec<String> {
        let which = Which::Handler(handler.to_string());
        let mut back = match self.app.put_back(&(), Some(which)).await {
            Ok(back) => back,
            Err(e) => return vec![format!("ERR {e}")],
        };
        let mut outcomes = Vec::new();
        while let Some(one) = back.next().await {
            outcomes.push(match one {
                Ok(letter) => match letter.outcome {
                    Some(replayed_dead_letter::Outcome::Handled(_)) => "handled".to_string(),
                    Some(replayed_dead_letter::Outcome::Suspended(_)) => "suspended".to_string(),
                    _ => "failed-again".to_string(),
                },
                Err(e) => format!("ERR {e}"),
            });
        }
        outcomes
    }

    async fn catch_up(&self, component: &str) -> Vec<String> {
        let behind = Scope::Behind(CatchUpBehind { aggregate: None });
        let mut caught = match self.app.catch_up(&(), component, behind).await {
            Ok(caught) => caught,
            Err(e) => return vec![format!("ERR {e}")],
        };
        let mut outcomes = Vec::new();
        while let Some(one) = caught.next().await {
            outcomes
                .push(one.map_or_else(|e| format!("ERR {e}"), |c| format!("{:?}", c.outcome())));
        }
        outcomes
    }
}

/// One request and its answer on `nats`, which a second subscription of this connection answers.
async fn ping(nats: &async_nats::Client) -> Result<(), Box<dyn std::error::Error>> {
    use futures::StreamExt as _;
    let subject = format!("pin-node.ping.{}", std::process::id());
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
