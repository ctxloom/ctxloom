//! The daemon's second application, the new core: the session and its policies and reactor, the runs that live in the runners' processes
//! behind the way to them, and a door of its own for those runners. Its own store file, its own keys, its own door: nothing is shared with
//! the old core and nothing translates between them.
//!
//! The person's door asks it for one thing: to open the session of a one-off request ([`NewCore::keeper`]).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use angzarr_coordinator::{Exposure, Reach};
use angzarr_embedded::angzarr_bus::{stop, Backoff, StopHandle};
use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::{Registry, Remote, Spawn, Time, Timestamp};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_embedded_serve::{edge, reads, ServedApp};
use angzarr_scheduler::domain::SchedulerAggregateClient;
use angzarr_store_sqlite::sqlx::sqlite::SqliteConnectOptions;
use angzarr_store_sqlite::sqlx::SqlitePool;
use angzarr_store_sqlite::SqliteTables;
use angzarr_store_sqlite::{connect, SqliteStore};
use file_system::Fs;
use futures::future::BoxFuture;
use runner_door::{
    angzarr_services, open_with, projector_service, Attached, Entropy, RunDoorKeys, RunnersDoor,
    SessionGate, ToRuns,
};
use session::default_session::DefaultSession;
use session::domain::{OpensAs, SessionClient, SessionRoot, StartWanted};
use session_app::default_runner_processes::DefaultRunnerProcesses;
use session_app::default_start_maker::DefaultStartMaker;
use session_app::default_stop_to_run::DefaultStopToRun;
use session_app::default_to_run::DefaultToRun;
use session_app::{Making, NoRunners, Refused, RunKeys, Runners, StartMaking, TakesBack};
use words_v2::domain::{Kind, Opening, Setup, StartWhy};
use worker_ports::{CallId, OpenSession, SessionKeeper, SessionOpened, SessionRefusal, SessionRow};

use session_views::Views;

use crate::Failure;

pub(crate) type Shop = App<Arc<SqliteStore>>;

/// The alarm clock, begun when the runners have had their short time to connect after a start of the daemon: what they tell on connecting
/// (a run that began, an agent that started) is recorded first, and an alarm that falls due on that finds it. The time is waited on
/// ctxloom's clock, from the moment of this start.
async fn after_the_start(
    keys: Arc<RunDoorKeys>,
    clock: Arc<dyn worker_ports::Clock>,
    wait: Duration,
    alarms: angzarr_scheduler::Clock,
    stopped: angzarr_embedded::angzarr_bus::Stop,
) {
    let until = clock.now().checked_add(wait).unwrap_or_else(|| clock.now());
    tokio::select! {
        biased;
        () = stopped.fired() => return,
        () = clock.sleep_until(until) => {}
    }
    // The key of a run that had ended before the start, whose runner did not come in the time, goes with its record.
    keys.drop_ended_without_a_runner();
    alarms
        .run(stopped, |e| {
            eprintln!("session alarm clock: {e}");
        })
        .await;
}

/// angzarr's time as the new core has it: the moment that stamps an event is the one clock that ctxloom reads (a test moves it, and it
/// stands at another day), so what an event says and what an alarm waits on are the same time. The pauses and the steady count are the
/// machine's: a retry is not held until a test moves the clock.
struct Stamped {
    clock: Arc<dyn worker_ports::Clock>,
    own: TokioTime,
}

impl Stamped {
    fn new(clock: Arc<dyn worker_ports::Clock>) -> Stamped {
        Stamped {
            clock,
            own: TokioTime::new(),
        }
    }
}

impl Time for Stamped {
    fn sleep(&self, after: Duration) -> BoxFuture<'_, ()> {
        self.own.sleep(after)
    }

    fn now(&self) -> Timestamp {
        timestamp(self.clock.now())
    }

    fn steady(&self) -> Duration {
        self.own.steady()
    }

    fn draw(&self) -> f64 {
        self.own.draw()
    }
}

pub(crate) fn timestamp(at: worker_rules::At) -> Timestamp {
    Timestamp::UNIX_EPOCH
        .checked_add(at.since_epoch())
        .unwrap_or(Timestamp::UNIX_EPOCH)
}

/// Reached when the start-maker is about to read for a start that the session wants: the session is opened, the start is not made. A
/// scenario holds or kills the daemon here.
pub const MAKING: worker_ports::Moment = worker_ports::Moment::new("new-core-making");

/// Reached when the run is to be begun and no runner is attached to receive it: the start is made, the run is not begun.
pub const BEGINNING: worker_ports::Moment = worker_ports::Moment::new("new-core-beginning");

/// Reached before a worktree is made, and after it is made and before that is recorded: a scenario holds or kills the daemon at each.
pub const WORKTREE_MAKING: worker_ports::Moment =
    worker_ports::Moment::new("new-core-worktree-making");
pub const WORKTREE_MADE: worker_ports::Moment = worker_ports::Moment::new("new-core-worktree-made");

/// Reached before the policy that tells a worker that the record of its run cannot be read sends its fact: a scenario holds it here, so
/// that the session has the damage and the worker has not heard.
pub const DAMAGE_TOLD: worker_ports::Moment =
    worker_ports::Moment::new("session-told-worker-damage");

/// How long a command of the person's door is waited for.
const LIMIT: Duration = Duration::from_secs(30);

/// What the new core is started with.
pub struct NewCoreSettings {
    /// Its one file: its events.
    pub file: PathBuf,
    /// Where the records of its runs' doors lie.
    pub doors: PathBuf,
    pub fs: Arc<dyn Fs>,
    pub entropy: Entropy,
    /// The reading of a start: the library, the settings and the trust, as the host has them.
    pub making: Arc<dyn Making>,
    /// The pauses before an event that is held (its runner is away) is sent again.
    pub held_retry: Backoff,
    /// ctxloom's clock, which the session's alarms are waited on (a test moves it).
    pub clock: Arc<dyn worker_ports::Clock>,
    /// The short time that the runners of the runs that live have, after a start of the daemon, to connect before an alarm of the
    /// sessions counts.
    pub runner_wait: Duration,
    /// The named moments of the process, which a scenario holds or kills at.
    pub moments: Arc<dyn worker_ports::Moments>,
    /// The worker's work with files: its worktree, its damaged record, the text that was agreed to.
    pub files: Arc<dyn worker_app::Files>,
}

/// What is the matter with the daemon at its start, while there is something: told by the door to whoever asks, until it is mended.
pub(crate) type Matter = Arc<tokio::sync::watch::Sender<Option<String>>>;

/// How long a start waits for the catching up and the first look at the runs before the core is handed on, so that the daemon answers.
const READY_WITHIN: Duration = Duration::from_secs(5);

/// What the door says while the daemon catches up with what was recorded before it was stopped.
const CATCHING_UP: &str = "the daemon is catching up with what was recorded before it was stopped (a runner may still be being ended): try again in a moment";

/// A task that is aborted when its handle goes: the end of the task that holds it ends it.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The new core, serving.
pub struct NewCore {
    app: Arc<Shop>,
    keys: Arc<RunDoorKeys>,
    door: Option<RunnersDoor>,
    pool: SqlitePool,
    views: Views,
    stop: Option<StopHandle>,
    clock_task: Option<tokio::task::JoinHandle<()>>,
    watch_task: Option<tokio::task::JoinHandle<()>>,
    matter: Matter,
    claims: crate::lock_watch::Claims,
    making: Arc<dyn Making>,
    clock: Arc<dyn worker_ports::Clock>,
    names: Arc<dyn worker_ports::outside::WorkerNames>,
    runners: Arc<dyn Runners>,
    fs: Arc<dyn Fs>,
    moments: Arc<dyn worker_ports::Moments>,
    stop_wait: StopWait,
}

/// What a stop gives its run before the daemon ends it: the setting `stop.wait`, asked each time a stop is asked.
pub type StopWait = Arc<dyn Fn() -> Duration + Send + Sync>;

/// The setting `stop.wait` as it stands before anything else says it.
const STOP_WAIT: Duration = Duration::from_secs(10);

/// The session of a one-off request is named by its call, and its one run by the session's name [inferred]. A dot in the call is
/// the separator of a run's number, so it is not kept.
pub fn session_name(call: &str) -> String {
    call.replace('.', "-")
}

/// What the new core records of the libraries' changes.
#[derive(Clone)]
pub struct Libraries(Arc<Shop>);

impl Libraries {
    /// The library as it is now: what differs from what the record holds is recorded as somebody else's change. `call` is the look.
    pub async fn observe(
        &self,
        call: &str,
        library: &str,
        files: Vec<worker_ports::LibraryFile>,
    ) -> Result<worker_ports::LibraryObserved, String> {
        worker_app::library_changes::observe(Arc::clone(&self.0), call, library, files).await
    }

    /// What a command did to the files of a library, told once under `change`.
    pub async fn record(
        &self,
        library: &str,
        change: &str,
        files: Vec<worker_ports::LibraryChange>,
    ) -> Result<worker_ports::LibraryChangeRecorded, String> {
        worker_app::library_changes::record(Arc::clone(&self.0), library, change, files).await
    }
}

impl NewCore {
    pub async fn start(settings: NewCoreSettings) -> Result<NewCore, Failure> {
        NewCore::start_with(settings, Arc::new(NoRunners)).await
    }

    /// The same, with the host that starts and ends the runners of children: [`NewCore::start`] has one that starts and ends nothing.
    #[expect(
        clippy::disallowed_methods,
        reason = "the daemon's composition: the one place that opens the store and hosts the application"
    )]
    #[expect(
        clippy::too_many_lines,
        reason = "the daemon's composition, in the order that it is made: the store, the application, its clock, its door, and the way out of each"
    )]
    pub async fn start_with(
        settings: NewCoreSettings,
        runners: Arc<dyn Runners>,
    ) -> Result<NewCore, Failure> {
        let keys = Arc::new(RunDoorKeys::new(
            Arc::clone(&settings.fs),
            settings.doors,
            settings.entropy,
            std::process::id(),
        ));
        // The keys of the runs that lived when the last daemon ended: their runners go on, and report to this one.
        keys.restore();
        let connections = connect::to_write(&settings.file, &connect::Settings::default()).await?;
        let store = Arc::new(SqliteStore::over(connections));
        // What the daemon reads of the runs, by projectors that the runners' applications call by name: a table of their own, in this file.
        let pool =
            SqlitePool::connect_with(SqliteConnectOptions::new().filename(&settings.file)).await?;
        let views = Views::create(pool.clone()).await?;
        let attached = Attached::new();
        // A key of a run that has ended goes when its runner has gone: what it still delivers is let through.
        keys.attached_to(&attached);
        let shop: Arc<std::sync::OnceLock<Arc<Shop>>> = Arc::default();
        let (registry, alarms) = registry_of(
            &keys,
            &attached,
            Hosts {
                runners: Arc::clone(&runners),
                moments: Arc::clone(&settings.moments),
                files: Arc::new(StagedFiles {
                    inner: Arc::clone(&settings.files),
                    moments: Arc::clone(&settings.moments),
                }),
                making: Arc::new(Staged {
                    inner: Arc::clone(&settings.making),
                    moments: Arc::clone(&settings.moments),
                    keys: Arc::clone(&keys),
                }),
                shop: Arc::clone(&shop),
            },
            &views,
            pool.clone(),
        )
        .await?;
        let app: Arc<Shop> = Arc::new(
            App::builder(
                Arc::clone(&store),
                registry,
                Stamped::new(Arc::clone(&settings.clock)),
            )
            .spawn_on(Arc::new(TokioSpawn::current()))
            .retry_on(settings.held_retry)
            // What angzarr marks as an alert (an event held with its alert, a dead letter, a suspended handler) is a line of the log.
            .on_serve_report(alerts::listener(|line| eprintln!("new core: {line}")))
            // The session's stream is the runners' door's to serve, to this machine only.
            .exposed(Exposure::new([
                ("session", Reach::Loopback),
                ("worker", Reach::Loopback),
            ]))
            .start()
            .await?,
        );
        let _ = shop.set(Arc::clone(&app));
        let (stop_all, stopped) = stop();
        let clock = alarms.clock(
            SchedulerAggregateClient::new(Arc::clone(&app)),
            crate::ClockTime::new(Arc::clone(&settings.clock)),
        );
        let clock_task = tokio::spawn(after_the_start(
            Arc::clone(&keys),
            Arc::clone(&settings.clock),
            settings.runner_wait,
            clock,
            stopped.clone(),
        ));
        let handlers = session_views::NAMES
            .into_iter()
            .filter_map(|name| views.handler(name).map(|h| (name.to_owned(), h)))
            .collect::<Vec<_>>();
        let spawn: Arc<dyn Spawn> = Arc::new(TokioSpawn::current());
        let time: Arc<dyn Time> = Arc::new(TokioTime::new());
        let served = edge(
            ServedApp::new(Arc::clone(&app)),
            reads(Arc::clone(&store), app.exposure().clone(), &app),
            SessionGate(keys.keys()),
            spawn,
            time,
        );
        let opened = async {
            let door = open_with(
                attached,
                keys.keys(),
                Arc::new(NoQuestions),
                SystemTime::now(),
                |door| projector_service(angzarr_services(door, served), handlers),
            )
            .await?;
            if let Err(failed) = keys.opened(&door.endpoint(), door.cert().clone()) {
                let _ = door.stop_within(Duration::from_secs(1)).await;
                return Err(failed
                    .into_iter()
                    .map(|e| e.to_string())
                    .collect::<Vec<_>>()
                    .join("; ")
                    .into());
            }
            Ok::<_, Failure>(door)
        }
        .await;
        // One way out for all: an error between the start of the application and its serving stops it in order, as the end of the core
        // does, before it is handed on (an application left running when its runtime goes can leave an event undone as a dead letter).
        let door = match opened {
            Ok(door) => door,
            Err(failure) => {
                stop_all.fire();
                let _ = clock_task.await;
                let _ = app.shutdown(Duration::ZERO).await;
                pool.close().await;
                return Err(failure);
            }
        };
        // What a kill lost of what was recorded and not handled is handled now, each component of its own; then the lock of every run that
        // is not over is waited for, whoever started its runner: a loss is told as a fact. A forced end that takes long, or a list of runs
        // that cannot be read, must not leave the daemon silent: the core is handed on when this is done or after READY_WITHIN, and until
        // it is done the door says what the matter is.
        let claims = crate::lock_watch::Claims::default();
        let matter: Matter = Arc::new(tokio::sync::watch::channel(Some(CATCHING_UP.to_owned())).0);
        let watch = tokio::spawn({
            let (app, views, runners, clock) = (
                Arc::clone(&app),
                views.clone(),
                Arc::clone(&runners),
                Arc::clone(&settings.clock),
            );
            let (claims, stopped, matter) = (claims.clone(), stopped.clone(), Arc::clone(&matter));
            async move {
                catch_up(&app).await;
                let watching = crate::lock_watch::begin(
                    &app, &views, &runners, &clock, &claims, &stopped, &matter,
                )
                .await;
                matter.send_replace(None);
                // Ended with this task: the waits for locks are on threads that no signal ends.
                let mut watching = AbortOnDrop(watching);
                let _ = (&mut watching.0).await;
            }
        });
        let _ =
            tokio::time::timeout(READY_WITHIN, matter.subscribe().wait_for(Option::is_none)).await;
        Ok(NewCore {
            app,
            keys,
            door: Some(door),
            pool,
            views,
            stop: Some(stop_all),
            clock_task: Some(clock_task),
            watch_task: Some(watch),
            matter,
            claims,
            making: settings.making,
            clock: settings.clock,
            names: Arc::new(worker_ports::outside::OwnNames),
            runners,
            fs: settings.fs,
            moments: settings.moments,
            stop_wait: Arc::new(|| STOP_WAIT),
        })
    }

    /// A stop gives its run the time that `wait` says when the stop is asked (the setting `stop.wait`); ten seconds until then.
    #[must_use]
    pub fn stopping_within(mut self, wait: StopWait) -> NewCore {
        self.stop_wait = wait;
        self
    }

    /// The names of the workers that the person opens come from `names`: the daemon's own harp names unless a test home gives them.
    #[must_use]
    pub fn naming(mut self, names: Arc<dyn worker_ports::outside::WorkerNames>) -> NewCore {
        self.names = names;
        self
    }

    /// What the person's door asks of it for the workers.
    pub fn worker_keeper(&self) -> Arc<dyn worker_ports::WorkerKeeper> {
        Arc::new(crate::worker_door::Keeper {
            app: Arc::clone(&self.app),
            making: Arc::clone(&self.making),
            views: self.views.clone(),
            keys: Arc::clone(&self.keys),
            names: Arc::clone(&self.names),
            runners: Arc::clone(&self.runners),
            fs: Arc::clone(&self.fs),
            moments: Arc::clone(&self.moments),
            claims: self.claims.clone(),
            matter: Arc::clone(&self.matter),
            stop_wait: Arc::clone(&self.stop_wait),
            clock: Arc::clone(&self.clock),
        })
    }

    /// What the person's door asks of it.
    pub fn keeper(&self) -> Arc<dyn SessionKeeper> {
        Arc::new(Keeper {
            views: self.views.clone(),
            app: Arc::clone(&self.app),
            keys: Arc::clone(&self.keys),
            making: Arc::clone(&self.making),
            clock: Arc::clone(&self.clock),
            stop_wait: Arc::clone(&self.stop_wait),
        })
    }

    /// The history of the libraries' changes, for the person's commands that change or look at a library. It outlives the core's shutdown:
    /// a call after it fails.
    pub fn libraries(&self) -> Libraries {
        Libraries(self.app())
    }

    /// What the daemon reads of the runs: the list of sessions and the transcript.
    pub fn views(&self) -> Views {
        self.views.clone()
    }

    /// The application, for a test that waits for it to be quiet.
    pub fn app(&self) -> Arc<Shop> {
        Arc::clone(&self.app)
    }

    pub async fn shutdown(mut self, within: Duration) {
        if let Some(stop_all) = self.stop.take() {
            stop_all.fire();
        }
        if let Some(task) = self.clock_task.take() {
            let _ = task.await;
        }
        if let Some(task) = self.watch_task.take() {
            // The waits for locks are on threads that no signal ends: the task is dropped, and they end with the program.
            task.abort();
        }
        if let Some(door) = self.door.take() {
            let _ = door.stop_within(Duration::from_secs(1)).await;
        }
        let _ = self.app.shutdown(within).await;
        self.pool.close().await;
    }
}

/// The runners of the new core are answered no question yet. A one-off request has today (on the old core, as a worker of kind one-off) all
/// the tools that ask the daemon: it opens, writes to, stops, clears and closes children, and lists the workers (itself not among them).
/// Every one of them needs the workers of the new core, which are not built; to serve them through the old core would be a bridge between
/// the two that a later step would delete. So each is refused, and says which it is and why, so that the agent tells the person.
struct NoQuestions;

fn not_yet(tool: &str) -> runner_wire::Refusal {
    runner_wire::Refusal::Unavailable {
        why: format!(
            "the tool {tool} needs the workers of the new core, which are not built yet: a one-off request on the new core has no tool that asks the daemon"
        ),
    }
}

macro_rules! unasked {
    ($name:ident, $ask:ty, $answer:ty) => {
        fn $name(
            &self,
            _: runner_wire::Who,
            _: $ask,
        ) -> BoxFuture<'_, Result<$answer, runner_wire::Refusal>> {
            Box::pin(async { Err(not_yet(stringify!($name))) })
        }
    };
}

impl runner_wire::DaemonAnswers for NoQuestions {
    unasked!(
        open_child,
        runner_wire::wire::OpenChild,
        runner_wire::wire::ChildOpened
    );
    unasked!(
        send_message,
        runner_wire::wire::SendMessage,
        runner_wire::wire::Sent
    );
    unasked!(
        stop_child,
        runner_wire::wire::StopChild,
        runner_wire::wire::ChildStopped
    );
    unasked!(
        clear_child,
        runner_wire::wire::ClearChild,
        runner_wire::wire::ChildCleared
    );
    unasked!(
        close_child,
        runner_wire::wire::CloseChild,
        runner_wire::wire::ChildClosed
    );
    fn list_workers(
        &self,
        _: runner_wire::Who,
    ) -> BoxFuture<'_, Result<runner_wire::wire::Workers, runner_wire::Refusal>> {
        Box::pin(async { Err(not_yet("list_workers")) })
    }
}

struct Keeper {
    views: Views,
    app: Arc<Shop>,
    keys: Arc<RunDoorKeys>,
    making: Arc<dyn Making>,
    clock: Arc<dyn worker_ports::Clock>,
    stop_wait: StopWait,
}

/// The start that a worker of a person's own would want first: the reading is asked the same.
pub(crate) fn wanted_of(name: &str, role: &str, directory: &str) -> StartWanted {
    wanted(
        name,
        &format!("{name}.1.1"),
        &OpenSession {
            role: role.to_owned(),
            directory: directory.into(),
            text: String::new(),
            degraded: false,
        },
    )
}

/// What the session wants of a start, as far as the person's request says it: the reading is asked the same.
fn wanted(session: &str, run: &str, asked: &OpenSession) -> StartWanted {
    let directory = asked.directory.display().to_string();
    StartWanted {
        again: false,
        run: run.to_owned(),
        why: StartWhy::First,
        opening: opening(session, asked, &directory),
        setup: Setup {
            program: String::new(),
            model: String::new(),
            effort: String::new(),
        },
        yes: false,
        may_miss: asked.degraded,
        conversation: String::new(),
        resumes_cut_turn: false,
        until: Timestamp::UNIX_EPOCH,
        for_message: false,
    }
}

fn opening(session: &str, asked: &OpenSession, directory: &str) -> Opening {
    Opening {
        name: session.to_owned(),
        worker: String::new(),
        kind: Kind::OneOff,
        role: asked.role.clone(),
        orchestrator: String::new(),
        orchestrator_in_container: false,
        project: directory.to_owned(),
        directory: directory.to_owned(),
        own_directory: true,
        branch: String::new(),
    }
}

fn unavailable(why: impl std::fmt::Display) -> SessionRefusal {
    SessionRefusal::Unavailable {
        why: why.to_string(),
    }
}

/// The row of a session in the list, as the keeper's door says it.
fn row_of(listed: &session_views::Listed) -> SessionRow {
    SessionRow {
        session: listed.session.clone(),
        run: listed.run.clone(),
        state: listed.state.clone(),
        why: if listed.state == "refused" {
            listed.how.clone()
        } else {
            String::new()
        },
        detail: listed.detail.clone(),
        advice: listed.advice.clone(),
    }
}

impl SessionKeeper for Keeper {
    fn transcript(
        &self,
        name: String,
    ) -> BoxFuture<'_, worker_ports::Reply<worker_ports::Transcript>> {
        Box::pin(async move { crate::new_core_inbox::transcript(&self.views, name).await })
    }

    fn stop_all(
        &self,
        call: CallId,
        with_agents: bool,
    ) -> BoxFuture<'_, worker_ports::Reply<worker_ports::DaemonStopped>> {
        Box::pin(async move {
            crate::new_core_stop::stop_all(
                &self.views,
                &self.app,
                &self.clock,
                (self.stop_wait)(),
                &call,
                with_agents,
            )
            .await
        })
    }

    fn follow(
        &self,
        session: String,
    ) -> futures::stream::BoxStream<'static, Result<SessionRow, String>> {
        // The row, now or when there is one, and again each time it changes, up to its last. The projection tells when: nobody polls.
        let start: (Views, String, Option<SessionRow>, bool) =
            (self.views.clone(), session, None, false);
        Box::pin(futures::stream::unfold(
            start,
            |(views, session, last, done)| async move {
                if done {
                    return None;
                }
                let seen = last.clone();
                let rows = match views
                    .until(|rows| {
                        rows.iter()
                            .find(|r| r.session == session)
                            .is_some_and(|r| Some(row_of(r)) != seen)
                    })
                    .await
                {
                    Ok(rows) => rows,
                    Err(e) => {
                        let why = format!("the list of runs cannot be read: {e}");
                        return Some((Err(why), (views, session, last, true)));
                    }
                };
                let Some(listed) = rows.iter().find(|r| r.session == session) else {
                    let why = "the session is not in the list of runs any more".to_owned();
                    return Some((Err(why), (views, session, last, true)));
                };
                let row = row_of(listed);
                let done = row.is_final();
                Some((Ok(row.clone()), (views, session, Some(row), done)))
            },
        ))
    }

    fn list_inbox(
        &self,
        ended: bool,
    ) -> BoxFuture<'_, worker_ports::Reply<Vec<worker_ports::Entry>>> {
        Box::pin(async move { crate::new_core_inbox::list(&self.views, ended).await })
    }

    fn show_entry(
        &self,
        name: String,
    ) -> BoxFuture<'_, worker_ports::Reply<worker_ports::EntryDetail>> {
        Box::pin(async move { crate::new_core_inbox::show(&self.views, name).await })
    }

    fn answer_entry(
        &self,
        call: CallId,
        name: String,
        answer: String,
    ) -> BoxFuture<'_, worker_ports::Reply<worker_ports::EntryDone>> {
        Box::pin(async move {
            crate::new_core_inbox::answer(&self.views, &self.app, &call, name, answer).await
        })
    }

    fn open_session(
        &self,
        call: CallId,
        asked: OpenSession,
    ) -> BoxFuture<'_, Result<SessionOpened, SessionRefusal>> {
        Box::pin(async move {
            let session = session_name(call.as_str());
            let run = format!("{session}.1");
            // The role is judged here too, so that a request for a role that is not there is told so at once, with the roles that are.
            // The start-maker reads again when the session wants the start: the first result counts.
            let making = Arc::clone(&self.making);
            let pre = wanted(&session, &run, &asked);
            let read = tokio::task::spawn_blocking(move || making.judge(&pre))
                .await
                .map_err(unavailable)?;
            let admission = read.map_err(|refused| match refused {
                Refused::Role { roles, .. } if !roles.is_empty() => SessionRefusal::NoSuchRole {
                    role: asked.role.clone(),
                    roles,
                },
                Refused::Role { detail, .. }
                | Refused::NeedsTheHost { detail }
                | Refused::Other { detail } => SessionRefusal::Refused {
                    // The code is the first word of what refuses; the rest is what it is about, as the judge said it.
                    code: detail
                        .split(|c: char| c == ':' || c == '\u{1f}' || c.is_whitespace())
                        .next()
                        .unwrap_or_default()
                        .to_owned(),
                    detail,
                },
            })?;
            // The key and its record first: the runner that is started when the start is made reads them.
            self.keys
                .ensure_session_key(&session, &run)
                .map_err(unavailable)?;
            let directory = asked.directory.display().to_string();
            SessionClient::new(Arc::clone(&self.app))
                .open_session(SessionRoot::of(Uuid::from_bytes(
                    worker_rules::session_root(&session),
                )))
                .opening(opening(&session, &asked, &directory))
                .setup(Setup {
                    program: String::new(),
                    model: String::new(),
                    effort: String::new(),
                })
                .title(String::new())
                .request(asked.text)
                .yes(false)
                .may_miss(asked.degraded)
                .opens_as(OpensAs::AtOnce)
                .until(Timestamp::UNIX_EPOCH)
                .run_goes_on(String::new())
                .send(Uuid::from_bytes(worker_rules::call_command(
                    call.as_str(),
                    "open",
                )))
                .await
                .map_err(unavailable)?;
            Ok(SessionOpened {
                record: self.keys.record_path(&run),
                session,
                run,
                notes: admission.missing,
            })
        })
    }
}

/// The keys of the runs, taken back by the reactor that follows their ends.
struct Ended(
    Arc<RunDoorKeys>,
    Arc<std::sync::OnceLock<Arc<Shop>>>,
    Arc<dyn Runners>,
    tokio::runtime::Handle,
);

impl TakesBack for Ended {
    /// The runner that was started for `run` has exited: the key of a run that has ended goes with it. A runner that settled the run and
    /// has exited with the run not ended and nobody holding the lock was lost itself, which is told as a fact.
    fn runner_gone(&self, run: &str) {
        self.0.detached(run);
    }

    fn settler_gone(&self, run: &str) {
        self.0.detached(run);
        let session = worker_rules::session_of(run).to_owned();
        let Some(app) = self.1.get().cloned() else {
            return;
        };
        if !self.2.lock_is_free(&session) {
            return;
        }
        let run = run.to_owned();
        let id = format!(
            "{run}/gone/exit/{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        );
        self.3.spawn(async move {
            let sent = SessionClient::new(app)
                .record_runner_gone(SessionRoot::of(Uuid::from_bytes(
                    worker_rules::session_root(&session),
                )))
                .run(run.clone())
                .send(&id)
                .await;
            if let Err(e) = sent {
                eprintln!("the loss of the runner of {run} could not be recorded: {e}");
            }
        });
    }

    fn make(&self, session: &str, run: &str) -> Result<String, String> {
        self.0
            .ensure_session_key(session, run)
            .map_err(|e| e.to_string())?;
        Ok(self.0.record_path(run).display().to_string())
    }

    fn take_back(&self, run: &str) {
        self.0.ended(run);
    }

    fn take_back_session(&self, session: &str) {
        self.0.session_ended(session);
    }
}

/// Everything that was recorded and not handled when the daemon was killed is handled now: each handler of its own, to the end.
async fn catch_up(app: &Arc<Shop>) {
    // Whatever is left behind is told, each handler and stream by name; the daemon is ready all the same (what waits is handled by the
    // handler's own tries, and nothing is lost).
    if let Err(left) = app.catch_up_all().await {
        for line in alerts::not_caught_up(&left) {
            eprintln!("new core: {line}");
        }
    }
}

/// What the host does for the new core: the runners, the named moments, the files of the workers and the reading of a start.
struct Hosts {
    runners: Arc<dyn Runners>,
    moments: Arc<dyn worker_ports::Moments>,
    files: Arc<dyn worker_app::Files>,
    making: Arc<dyn Making>,
    /// Filled when the application is made: what tells a runner that is gone needs it.
    shop: Arc<std::sync::OnceLock<Arc<Shop>>>,
}

/// What the new core is made of: the session, its policies and reactors, the runs behind the way to them, and the alarms.
async fn registry_of(
    keys: &Arc<RunDoorKeys>,
    attached: &Attached,
    hosts: Hosts,
    views: &Views,
    pool: SqlitePool,
) -> Result<(Registry, angzarr_scheduler::Alarms), Failure> {
    let Hosts {
        runners,
        moments,
        files,
        making,
        shop,
    } = hosts;
    let mut registry = Registry::new();
    registry.with(session::adapters::Session(DefaultSession::default()))?;
    // The history of the libraries' changes: kept beside the sessions, for the person's commands that change a library.
    registry.with(library_changes::adapters::LibraryChanges(
        library_changes::default_library_changes::DefaultLibraryChanges::default(),
    ))?;
    registry.with(session_app::adapters::ToRun(DefaultToRun))?;
    registry.with(session_app::adapters::StopToRun(DefaultStopToRun))?;
    // The worker beside the session, with what the page puts around it.
    registry.with(worker_v2::adapters::Worker(
        worker_v2::default_worker::DefaultWorker::default(),
    ))?;
    registry.with(worker_app::adapters::ToSession(
        worker_app::default_to_session::DefaultToSession,
    ))?;
    // The messages that the worker owes go to its present run, over the runners' connections: a policy of its own, so that a run that
    // cannot be reached holds up no stop.
    registry.with(worker_app::adapters::MessagesToRun(
        worker_app::default_messages_to_run::DefaultMessagesToRun,
    ))?;
    registry.with(worker_app::adapters::WorkerFiles(
        worker_app::default_worker_files::DefaultWorkerFiles {
            files: worker_app::HostFiles::new(files),
        },
    ))?;
    registry.with(worker_app::adapters::Family(
        worker_app::default_family::DefaultFamily,
    ))?;
    registry.with(worker_alarms_v2::adapters::WorkerAlarmsV2(
        worker_alarms_v2::default_worker_alarms_v2::DefaultWorkerAlarmsV2,
    ))?;
    registry.with(session_app::adapters::ToWorker(ToWorkerAt {
        inner: session_app::default_to_worker::DefaultToWorker,
        moments: Arc::clone(&moments),
    }))?;
    registry.with(session_alarms::adapters::Alarms(
        session_alarms::default_alarms::DefaultAlarms,
    ))?;
    registry.with(session_app::adapters::RunnerProcesses(
        DefaultRunnerProcesses {
            keys: Some(RunKeys::new(
                Arc::new(Ended(
                    Arc::clone(keys),
                    shop,
                    Arc::clone(&runners),
                    tokio::runtime::Handle::current(),
                )),
                runners,
            )),
        },
    ))?;
    registry.with(session_views::adapters::WorkerList(
        session_views::default_worker_list::DefaultWorkerList {
            views: Some(views.clone()),
        },
    ))?;
    let alarms = angzarr_scheduler::register(&mut registry, SqliteTables::on(pool)).await?;
    registry.with(session_app::adapters::StartMaker(DefaultStartMaker {
        making: StartMaking::new(making),
    }))?;
    // A run that holds no key is over (its end is on record), or never began: what is meant for it is answered, and held no longer.
    let held = Arc::clone(keys);
    registry.remote(
        "run",
        Remote::new(ToRuns::new(
            attached.clone(),
            Arc::new(move |root: &[u8]| {
                moments.reached(BEGINNING);
                !held.holds_run_with_root(root)
            }),
        ))
        .limit(LIMIT),
    )?;
    Ok((registry, alarms))
}

/// The policy that tells the worker of what its session records, with [`DAMAGE_TOLD`] reached before it tells of a damaged record. It
/// decides nothing of its own: each event goes to the policy itself.
struct ToWorkerAt {
    inner: session_app::default_to_worker::DefaultToWorker,
    moments: Arc<dyn worker_ports::Moments>,
}

type ToldWorker = Result<
    session_app::domain::Outputs<session_app::domain::ToWorkerSends>,
    session_app::domain::Bug,
>;

impl session_app::domain::ToWorker for ToWorkerAt {
    fn start_made(
        &self,
        e: &session::domain::StartMade,
        c: &session_app::domain::PolicyContext,
    ) -> ToldWorker {
        self.inner.start_made(e, c)
    }
    fn model_chosen(
        &self,
        e: &session::domain::ModelChosen,
        c: &session_app::domain::PolicyContext,
    ) -> ToldWorker {
        self.inner.model_chosen(e, c)
    }
    fn run_ended(
        &self,
        e: &session::domain::RunEnded,
        c: &session_app::domain::PolicyContext,
    ) -> ToldWorker {
        if e.store_damaged {
            self.moments.reached(DAMAGE_TOLD);
        }
        self.inner.run_ended(e, c)
    }
    fn start_refused(
        &self,
        e: &session::domain::StartRefused,
        c: &session_app::domain::PolicyContext,
    ) -> ToldWorker {
        self.inner.start_refused(e, c)
    }
    fn session_given_up(
        &self,
        e: &session::domain::SessionGivenUp,
        c: &session_app::domain::PolicyContext,
    ) -> ToldWorker {
        self.inner.session_given_up(e, c)
    }
    fn session_ended(
        &self,
        e: &session::domain::SessionEnded,
        c: &session_app::domain::PolicyContext,
    ) -> ToldWorker {
        self.inner.session_ended(e, c)
    }
    fn run_taken_over(
        &self,
        e: &session::domain::RunTakenOver,
        c: &session_app::domain::PolicyContext,
    ) -> ToldWorker {
        self.inner.run_taken_over(e, c)
    }
    fn stream_deleted(&self, c: &session_app::domain::PolicyContext) -> ToldWorker {
        self.inner.stream_deleted(c)
    }
    fn stream_ended(&self, c: &session_app::domain::PolicyContext) -> ToldWorker {
        self.inner.stream_ended(c)
    }
}

/// The reading of the start-maker: the moment is reached before it reads, which is not when the person's door judges the role.
struct Staged {
    inner: Arc<dyn Making>,
    moments: Arc<dyn worker_ports::Moments>,
    keys: Arc<RunDoorKeys>,
}

impl Making for Staged {
    /// A start of a child that is made has its run's key and record made with it, before `StartMade` is recorded: `ToRun` meets the event
    /// at once, and a run that holds no key is a run that is over, which is answered and held no longer. A one-off request's key is made
    /// by the door that opens it. `[inferred]` The page does not say who makes the key of a child's run.
    fn admit(&self, wanted: &StartWanted) -> Result<session_app::Admission, Refused> {
        self.moments.reached(MAKING);
        let admitted = self.inner.admit(wanted)?;
        // A child's runner is started by the daemon; a person's own is her command, which finds the key's record named in the door's answer.
        if matches!(wanted.opening.kind, Kind::Child | Kind::Own) {
            self.keys
                .ensure_session_key(&wanted.opening.name, &wanted.run)
                .map_err(|e| Refused::Other {
                    detail: format!("the key of the run could not be made: {e}"),
                })?;
        }
        Ok(admitted)
    }

    fn judge(&self, wanted: &StartWanted) -> Result<session_app::Admission, Refused> {
        self.inner.judge(wanted)
    }
}

/// The files of the workers: the moments are reached around the making of a worktree, where a kill leaves it made and not recorded.
struct StagedFiles {
    inner: Arc<dyn worker_app::Files>,
    moments: Arc<dyn worker_ports::Moments>,
}

impl worker_app::Files for StagedFiles {
    fn make_tree(
        &self,
        worker: &str,
        project: &str,
        commit: &str,
    ) -> Result<worker_app::Tree, worker_app::NoTree> {
        self.moments.reached(WORKTREE_MAKING);
        let made = self.inner.make_tree(worker, project, commit);
        self.moments.reached(WORKTREE_MADE);
        made
    }

    fn end_tree(
        &self,
        worker: &str,
        project: &str,
        directory: &str,
        branch: &str,
    ) -> worker_app::Ended {
        self.inner.end_tree(worker, project, directory, branch)
    }

    fn set_aside(&self, worker: &str, session: &str, file: &str) -> Result<String, String> {
        self.inner.set_aside(worker, session, file)
    }

    fn write_change(
        &self,
        directory: &str,
        change: &worker_v2::domain::Change,
    ) -> worker_app::Written {
        self.inner.write_change(directory, change)
    }
}
