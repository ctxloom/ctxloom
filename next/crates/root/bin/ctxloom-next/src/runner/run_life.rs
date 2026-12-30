//! The life of the runner of a one-off request on `run-v2`: it takes the runner's lock, opens its run's store and the agent's door,
//! attaches to the daemon's door with the run's key and serves the run to it, waits until the run is over, tells the daemon what is left
//! to tell (for a bound), and hands the answer on.
//!
//! In order: the lock; the store; what an earlier runner of this run left (its agent is ended, a turn it had is cut, the run is lost);
//! the agent's door; the hold of the reactor `agent-driver` (only a process that finds its run unbegun begins it); the signals; attach;
//! wait for `RunEnded` or for the word that the start was refused; the bounded telling; the parts end.
//!
//! It uses no NATS: the daemon's commands arrive over the connection that this process opens, and what the run tells the daemon goes
//! over the same door as facts. What it never does: open the daemon's store, read a role or a setting, write a key into an event, a
//! log or an argument list.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

use angzarr_coordinator::angzarr_coordinator_base::{Answer, Answered};
use angzarr_coordinator::{
    Allowlist, Arrival, BodyKind, Commands, Credential, Exposure, Gate,
    Principal, Reach, Served, Synced, Unauthenticated,
};
use angzarr_coordinator_grpc::DeclareArrival;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::command_handler_coordinator_service_server::CommandHandlerCoordinatorServiceServer;
use angzarr_embedded::markup::{AggregateRoot as _, DomainMessage};
use angzarr_embedded::v1::{
    component_descriptor, CommandBook, ComponentDescriptor, Cover, ProjectorDescriptor,
    ReferenceBook, Uuid,
};
use angzarr_embedded::{BoxFuture, Payload as _, Registry, Remote, Spawn, Time};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_embedded_serve::{edge, reads, ServedApp};
use angzarr_store_sqlite::{connect, SqliteStore};
use run_app::default_agent_driver::DefaultAgentDriver;
use run_app::{Desk, Driving, Facts, Reading, Setting};
use run_v2::default_run::DefaultRun;
use run_v2::domain::{
    BeginRun, EndRun, PostMessage, RecordAskAnswered, RunClient, RunEvent, RunRoot, StopRun,
};
use runner_wire::{RunnerAsks, MAX_MESSAGE};
use runner_wire_grpc::{GrpcAsks, GrpcProjector, GrpcReports};
use tonic::service::Routes;
use words_v2::domain::{Ending, Launch, TurnHow};
use worker_bus::os_entropy;
use worker_ports::{Clock, DoorAddress, RunnerLock as _, WorkerAt, WorkerName};

use super::brought::{Brought, Check};
use super::life::{leftovers, make_body, signal_heard, Host};
use super::run_door::RunDoor;
use super::store;
use crate::error::{boxed, Failure, NextError};

type Shop = App<Arc<SqliteStore>>;
/// The hold of the agent as the reactor and the process have it: filled once.
type Cell = Arc<OnceLock<Arc<Driving>>>;

/// How long an ask of the agent waits for an answer before the run declines it: five minutes, a setting of the program `[inferred]`.
pub const ASK_WAIT: Duration = Duration::from_secs(300);
/// What a stop gives the agent to go before it is ended by force.
const GRACE: Duration = Duration::from_secs(10);
/// What an agent of a runner that was lost is given to go.
const LEFTOVER_GRACE: Duration = Duration::from_secs(10);
/// How long a call to the daemon's session is given.
const SESSION_WITHIN: Duration = Duration::from_secs(10);
/// How long a call to the run's own application is given.
const WITHIN: Duration = Duration::from_secs(10);
/// How long a one-off request waits, at its end, for the daemon to take what the run has to tell. A request does not wait for ever for a
/// daemon that is away: what is left stays in the run's own store.
pub const TELL_WITHIN: Duration = Duration::from_secs(10);
/// How long, after a signal, the request waits for its end to be recorded: the agent is ended at once (and by force when its time to go,
/// [`GRACE`], is over), and a record that takes nothing does not hold the person's command beyond that and a few seconds `[inferred]`.
pub const SIGNAL_RECORD_WITHIN: Duration = Duration::from_secs(15);
/// How long before the runner attaches again when its attachment was lost or the daemon is away.
const ATTACH_AGAIN: Duration = Duration::from_secs(1);

/// What the runner of a one-off request is given by the daemon's half.
#[derive(Clone, Debug)]
pub struct Params {
    pub run: String,
    pub session: String,
    /// The record of the run's door, which the daemon writes: the door's address and certificate, and the run's key. The key is in no
    /// argument list and no log.
    pub record: PathBuf,
    /// The project's directory, where the agent works.
    pub directory: PathBuf,
    /// What the person was told of the start before it was made: what the start says besides is said by the runner.
    pub noted: Vec<String>,
    /// How long an ask waits for the person: [`ASK_WAIT`].
    pub ask_wait: Duration,
    /// How long, at its end, the request waits for the daemon to take what the run has to tell: [`TELL_WITHIN`].
    pub tell_within: Duration,
    /// A test's seam: the life fails when the store is open, to show that one way out stops the application and clears the secret files.
    #[cfg(test)]
    pub(crate) fails_when_open: bool,
    /// A test's seam: a read of the run's record fails once the agent has started, to show that the agent is ended and waited for.
    #[cfg(test)]
    pub(crate) fails_reading_when_agent_is_up: bool,
}

impl Params {
    pub fn new(run: &str, session: &str, record: PathBuf, directory: PathBuf) -> Params {
        Params {
            run: run.to_owned(),
            session: session.to_owned(),
            record,
            directory,
            noted: Vec::new(),
            ask_wait: ASK_WAIT,
            tell_within: TELL_WITHIN,
            #[cfg(test)]
            fails_when_open: false,
            #[cfg(test)]
            fails_reading_when_agent_is_up: false,
        }
    }

    /// An ask waits `wait` for an answer.
    #[must_use]
    pub fn asking_for(mut self, wait: Duration) -> Params {
        self.ask_wait = wait;
        self
    }

    /// What the person was told already of the start.
    #[must_use]
    pub fn noted(mut self, noted: Vec<String>) -> Params {
        self.noted = noted;
        self
    }

    /// The request waits `within` at its end for the daemon.
    #[must_use]
    pub fn telling_within(mut self, within: Duration) -> Params {
        self.tell_within = within;
        self
    }
}

/// A start that was refused: why, and what to do. What the daemon's half knows of the session's row, told to the runner that waits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartRefused {
    pub why: String,
    /// What it is about, as the judge said it: a refusal with fields keeps them.
    pub detail: String,
    pub advice: String,
}

/// An ask that nobody answered in time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unanswered {
    pub call: String,
    pub tool: String,
    pub input: String,
}

/// What came of the request: the events of its run, from which its answer and its end are read, and what only this process knows.
#[derive(Clone, Debug)]
pub struct Done {
    pub events: Vec<RunEvent>,
    /// The start was refused, and the run never began: no event of it is here.
    pub refused: Option<StartRefused>,
    /// What the program said of why it could not start or has gone: in this process, and in no event.
    pub reasons: Vec<String>,
    /// The signal that ended this process's wait, and with it the request.
    pub signalled: Option<i32>,
    /// Whether the daemon took all that the run had to tell it, in the time that was given: a daemon that is away does not hold the
    /// request, and what is left stays in the run's own store.
    pub told: bool,
    /// Why the record would not take what the run told, when it did not and the request ended all the same (a signal ended the wait): said
    /// once, by whoever prints it.
    pub trouble: Option<String>,
}

impl Done {
    /// What the agent answered: the text of the turn that was completed, if one was, and nothing else.
    pub fn answer(&self) -> Option<String> {
        self.events.iter().rev().find_map(|e| match e {
            RunEvent::TurnEnded(t) if t.how == TurnHow::Completed => Some(t.text.clone()),
            _ => None,
        })
    }

    /// How the run ended.
    pub fn ending(&self) -> Option<Ending> {
        self.events.iter().find_map(|e| match e {
            RunEvent::RunEnded(ended) => Some(ended.how),
            _ => None,
        })
    }

    /// What the agent's turn said of why it failed, if a turn failed.
    pub fn failed(&self) -> Option<String> {
        self.events.iter().rev().find_map(|e| match e {
            RunEvent::TurnEnded(t) if t.how == TurnHow::Failed => Some(t.text.clone()),
            _ => None,
        })
    }

    /// When the usage limit lifts, if the run ended at one that named a time.
    pub fn limit_until(&self) -> Option<angzarr_embedded::Timestamp> {
        self.events.iter().find_map(|e| match e {
            RunEvent::RunEnded(ended)
                if ended.how == Ending::Limit
                    && ended.until != angzarr_embedded::Timestamp::UNIX_EPOCH =>
            {
                Some(ended.until)
            }
            _ => None,
        })
    }

    /// The ask that nobody answered, if the request ended at one.
    pub fn unanswered(&self) -> Option<Unanswered> {
        if self.ending() != Some(Ending::AskUnanswered) {
            return None;
        }
        let declined = self.events.iter().find_map(|e| match e {
            RunEvent::AskEnded(a) if a.how == run_v2::domain::AskHow::Declined => {
                Some(a.call.clone())
            }
            _ => None,
        })?;
        self.events.iter().find_map(|e| match e {
            RunEvent::AskRaised(a) if a.call == declined => Some(Unanswered {
                call: a.call.clone(),
                tool: a.tool.clone(),
                input: a.input.clone(),
            }),
            _ => None,
        })
    }
}

fn failed(what: &str, e: impl std::fmt::Display) -> Failure {
    boxed(NextError::RunnerFailed {
        why: format!("{what}: {e}"),
    })
}

fn url<M: DomainMessage>() -> String {
    <M::Wire as prost::Name>::type_url()
}

fn run_cover(run: &str) -> Cover {
    Cover {
        aggregate: "run".to_owned(),
        root: Some(Uuid::from_bytes(worker_rules::run_root(run))),
        edition: None,
    }
}

/// What the daemon may send to the run: the wishes of its session, and the person's answer to an ask. Of this run and no other.
struct DaemonGate {
    run: String,
}

impl Gate for DaemonGate {
    type Identity = ();

    fn identify<'a>(
        &'a self,
        _: Arrival,
        _: Option<&'a Credential>,
    ) -> BoxFuture<'a, Result<Principal<()>, Unauthenticated>> {
        let allowed = Allowlist::none()
            .send(BodyKind::Command, url::<BeginRun>())
            .send(BodyKind::Command, url::<PostMessage>())
            .send(BodyKind::Command, url::<StopRun>())
            .send(BodyKind::Command, url::<EndRun>())
            .send(BodyKind::Fact, url::<RecordAskAnswered>());
        Box::pin(std::future::ready(Ok(Principal::new((), allowed))))
    }

    fn owns(&self, _: &(), cover: &Cover) -> bool {
        cover.aggregate == "run"
            && cover
                .root
                .as_ref()
                .is_some_and(|root| root.value.as_ref() == worker_rules::run_root(&self.run))
    }
}

/// The run's commands as the daemon's edge sees them, with one addition: a stop that the record cannot take is acted on all the same,
/// once the record has said so. The page says a stop acts even if it cannot be recorded. A stop that is recorded is acted on by the
/// reactor, after it is on record.
struct ActsOnStop<S> {
    inner: S,
    act: Arc<dyn Fn() + Send + Sync>,
}

/// Whether the book is the command that stops a run.
fn stops(book: &CommandBook) -> bool {
    book.page
        .as_ref()
        .and_then(|page| page.payload.as_ref())
        .is_some_and(|any| any.type_url == url::<StopRun>())
}

impl<S: Commands> Commands for ActsOnStop<S> {
    type Failure = S::Failure;

    fn unknown_aggregate(&self, aggregate: &str) -> S::Failure {
        self.inner.unknown_aggregate(aggregate)
    }

    fn handle<'a>(&'a self, book: CommandBook) -> BoxFuture<'a, Result<Answer, S::Failure>> {
        let stop = stops(&book);
        let asked = self.inner.handle(book);
        Box::pin(async move {
            let answered = asked.await;
            if stop && answered.is_err() {
                (self.act)();
            }
            answered
        })
    }

    fn handle_sync<'a>(
        &'a self,
        book: CommandBook,
        handlers: Vec<String>,
    ) -> BoxFuture<'a, Result<Answer<Synced>, S::Failure>> {
        let stop = stops(&book);
        let asked = self.inner.handle_sync(book, handlers);
        Box::pin(async move {
            let answered = asked.await;
            if stop && answered.is_err() {
                (self.act)();
            }
            answered
        })
    }

    fn record<'a>(&'a self, book: ReferenceBook) -> BoxFuture<'a, Result<Answered, S::Failure>> {
        self.inner.record(book)
    }

    fn record_sync<'a>(
        &'a self,
        book: ReferenceBook,
        handlers: Vec<String>,
    ) -> BoxFuture<'a, Result<Synced, S::Failure>> {
        self.inner.record_sync(book, handlers)
    }
}

impl<S: Served> Served for ActsOnStop<S> {
    fn exposure(&self) -> &Exposure {
        self.inner.exposure()
    }
}

/// What reads the servers and the guards of a launch from the library, as the launch finds it now, and compares them with what was
/// judged. What it read is kept for the launch itself: the agent is given that, and nothing that was not compared.
struct Reader {
    at: crate::asked::Where,
    /// The agent's body, which hears what the agent's hooks report, and the cell where the door finds what hears them.
    hooks: Option<(Arc<worker_runner::RunnerBody>, runner_app::HookCell)>,
    brought: Arc<OnceLock<Brought>>,
    /// What the person was told already of the start.
    noted: Vec<String>,
}

impl Reader {
    /// The hooks of the agent: what they report goes to the body, and the guidance that the library gained since the start is given by
    /// them, as it was for every run. What the agent was launched with is the start's own text: what it holds of the library's blocks
    /// is not given again. [inferred] A request has no later run to read what hooks gave, so nothing of it is recorded.
    fn hear_hooks(&self, launch: &Launch) {
        use std::path::Path;
        let Some((body, cell)) = &self.hooks else {
            return;
        };
        let config = crate::real::FileConfig::new(Arc::clone(&self.at.fs), self.at.root.clone())
            .with_libraries(self.at.libraries(&launch.library_home));
        let (role, folder) = (&launch.opening.role, &launch.opening.directory);
        let names = std::collections::BTreeMap::new();
        let items: Vec<String> = config
            .guidance_items(role, Path::new(folder), &names)
            .unwrap_or_default()
            .into_iter()
            .map(|i| i.block)
            .collect();
        let text = launch
            .guidance
            .iter()
            .map(|g| g.text.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        let launched = super::guidance::held_in(&text, &items);
        let guidance = super::life::Guidance::new(config, role, folder, names, launched);
        let _ = cell.set(Arc::new(super::life::BodyHooks(
            Arc::clone(body),
            Arc::new(guidance),
            Arc::new(|_| {}),
        )));
    }

    fn compare(brought: &Brought) -> Vec<String> {
        match brought.check() {
            Some(Check::Same) => Vec::new(),
            Some(Check::Changed(changes)) => changes,
            // A library that cannot be read now, for a role that was to bring something, is a difference.
            None if brought.expects => vec!["the library cannot be read".to_owned()],
            None => Vec::new(),
        }
    }
}

impl Reading for Reader {
    fn differs(&self, launch: &Launch) -> Vec<String> {
        // What the start says is missing, and the person was not told when the session was opened (what the companions could not bring):
        // said here, on the standard error that the person's process shares.
        for note in launch.missing.iter().filter(|n| !self.noted.contains(n)) {
            eprintln!("{}", worker_cli::plain::line(note));
        }
        // The entries of the servers are read from the place the start was judged from, and with what her settings left out of the role.
        let libraries = self.at.libraries(&launch.library_home);
        let mut brought = Brought::of_launch(libraries, launch);
        let mut differs = Self::compare(&brought);
        if !differs.is_empty() && !launch.servers.is_empty() {
            // A server that a companion brought is in no file: the companion that brought it is asked once more, and what it brings
            // now is compared with what was judged by its content id.
            let wants = crate::asked::Wants {
                role: &launch.opening.role,
                folder: &launch.opening.directory,
                trusted: launch.trusted,
                library_home: &launch.library_home,
            };
            if let Ok(gathered) = crate::asked::gather(&self.at, &wants) {
                brought = brought.with(gathered.held);
                differs = Self::compare(&brought);
            }
        }
        let _ = self.brought.set(brought);
        self.hear_hooks(launch);
        differs
    }
}

/// The run's App, served to the daemon that attaches, and the pieces to serve it again at each attachment.
struct Opened {
    #[cfg(test)]
    fails_reading_when_agent_is_up: bool,
    app: Arc<Shop>,
    store: Arc<SqliteStore>,
    act_on_stop: Arc<dyn Fn() + Send + Sync>,
}

#[expect(
    clippy::disallowed_methods,
    reason = "the runner is the one writer of its run's own store"
)]
async fn open_store(
    host: &Host<'_>,
    params: &Params,
    hold: &Cell,
    act_on_stop: Arc<dyn Fn() + Send + Sync>,
) -> Result<Opened, Failure> {
    let worker = WorkerName::from(params.session.as_str());
    let file = host.places.run_store(&worker, &params.run).map_err(boxed)?;
    if let Some(dir) = file.parent() {
        host.places.make_dir(&*host.fs, dir).map_err(boxed)?;
    }
    let sqlite = Arc::new(SqliteStore::over(
        connect::to_write(&file, &connect::Settings::default())
            .await
            .map_err(|e| failed("the run's store", e))?,
    ));
    let mut registry = Registry::new();
    run_v2::register_run(&mut registry, DefaultRun::default).map_err(|e| failed("the run", e))?;
    run_app::register_to_daemon(&mut registry, run_app::default_to_daemon::DefaultToDaemon)
        .map_err(|e| failed("the report to the daemon", e))?;
    run_app::register_agent_driver(
        &mut registry,
        DefaultAgentDriver {
            driving: Arc::clone(hold),
        },
    )
    .map_err(|e| failed("the agent-driver", e))?;
    // What the policy tells the session goes to the daemon over the runner's own connection, as the run's key says.
    registry
        .remote(
            "session",
            Remote::new(GrpcReports::for_session(
                Arc::clone(&host.fs),
                params.record.clone(),
                params.session.clone(),
            ))
            .limit(SESSION_WITHIN),
        )
        .map_err(|e| failed("the session", e))?;
    // The list, the transcript and the inbox of the daemon follow the run over the same door: each is a handler of the daemon, called by name.
    for name in session_views::NAMES {
        registry
            .described_projector(
                ComponentDescriptor {
                    name: name.to_owned(),
                    rules_version: "1".to_owned(),
                    kind: Some(component_descriptor::Kind::Projector(ProjectorDescriptor {
                        input_aggregates: vec!["run".to_owned()],
                    })),
                },
                GrpcProjector::for_session(
                    Arc::clone(&host.fs),
                    params.record.clone(),
                    params.session.clone(),
                    name,
                ),
            )
            .map_err(|e| failed("a projector", e))?;
    }
    let alert = store::stderr_alert();
    let app = App::builder(Arc::clone(&sqlite), registry, TokioTime::new())
        .spawn_on(Arc::new(TokioSpawn::current()))
        .exposed(Exposure::new([("run", Reach::Loopback)]))
        .retry_on(store::held_retry())
        .on_serve_report(alerts::listener(move |line| alert(line)))
        .start()
        .await
        .map_err(|e| failed("the run's application", e))?;
    Ok(Opened {
        #[cfg(test)]
        fails_reading_when_agent_is_up: params.fails_reading_when_agent_is_up,
        app: Arc::new(app),
        store: sqlite,
        act_on_stop,
    })
}

impl Opened {
    /// What the daemon is served at each attachment: the run, behind the gate that lets it send its wishes.
    fn routes(&self, run: &str) -> Routes {
        let spawn: Arc<dyn Spawn> = Arc::new(TokioSpawn::current());
        let time: Arc<dyn Time> = Arc::new(TokioTime::new());
        let served = edge(
            ActsOnStop {
                inner: ServedApp::new(Arc::clone(&self.app)),
                act: Arc::clone(&self.act_on_stop),
            },
            reads(
                Arc::clone(&self.store),
                self.app.exposure().clone(),
                &self.app,
            ),
            DaemonGate {
                run: run.to_owned(),
            },
            spawn,
            time,
        );
        Routes::new(DeclareArrival::new(
            CommandHandlerCoordinatorServiceServer::new(served)
                .max_decoding_message_size(MAX_MESSAGE)
                .max_encoding_message_size(MAX_MESSAGE),
            Arrival::Loopback,
        ))
    }

    /// The events of the run. A read that fails is no "no events": it is the store's trouble, and says so.
    async fn events(&self, run: &str) -> Result<Vec<RunEvent>, Failure> {
        let pages = self
            .app
            .events(&run_cover(run))
            .await
            .map_err(|e| failed("the run's record", e))?;
        let events: Vec<RunEvent> = pages
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .filter_map(|any| RunEvent::from_any(any).ok())
            .collect();
        #[cfg(test)]
        if self.fails_reading_when_agent_is_up
            && events
                .iter()
                .any(|e| matches!(e, RunEvent::AgentStarted(_)))
        {
            return Err(failed("the run's record", "a test's read fails"));
        }
        Ok(events)
    }
}

/// Attaches to the daemon, and again each time the attachment is lost or the daemon is away, until the run is over: never given up.
async fn stay_attached(
    asks: Arc<GrpcAsks>,
    opened: Arc<Opened>,
    run: String,
    clock: Arc<dyn Clock>,
    over: tokio::sync::watch::Receiver<bool>,
) {
    while !*over.borrow() {
        let _ = asks.attach(opened.routes(&run)).await;
        let now = clock.now();
        let again = now.checked_add(ATTACH_AGAIN).unwrap_or(now);
        tokio::select! {
            () = clock.sleep_until(again) => {}
            () = wait_for_true(over.clone()) => {}
        }
    }
}

async fn wait_for_true(mut over: tokio::sync::watch::Receiver<bool>) {
    while !*over.borrow_and_update() {
        if over.changed().await.is_err() {
            return;
        }
    }
}

/// A turn that began and has not ended in what a run recorded.
fn turn_running(events: &[RunEvent]) -> bool {
    events
        .iter()
        .rev()
        .find_map(|e| match e {
            RunEvent::TurnStarted(_) => Some(true),
            RunEvent::TurnEnded(t) if !t.goes_on => Some(false),
            _ => None,
        })
        .unwrap_or(false)
}

/// A run that was begun and has not ended, found by a runner that did not begin it: its agent may still run, and is ended, with all it
/// started, first; the turn that it had is cut; the run is lost.
async fn settle_lost(
    host: &Host<'_>,
    params: &Params,
    facts: &Facts,
    earlier: &[RunEvent],
) -> Result<(), Failure> {
    let worker = WorkerName::from(params.session.as_str());
    let home = host.places.worker_home(&worker).map_err(boxed)?;
    leftovers(host)
        .end_all(&home, LEFTOVER_GRACE)
        .map_err(|e| match e {
            worker_runner::Leftover::CannotEnd(cannot) => boxed(NextError::OldAgentRuns {
                worker: params.session.clone(),
                place: format!("process {} on this machine", cannot.pid),
                why: cannot.ext_err_txt,
            }),
            other => failed("the agent of the runner before", other),
        })?;
    facts
        .lost(turn_running(earlier))
        .await
        .map_err(|e| failed("the end of the run", e))
}

/// The agent's door and the hold of the agent: what the reactor `agent-driver` acts with, and the door that the agent calls back.
async fn assemble(
    host: &Host<'_>,
    params: &Params,
    opened: &Arc<Opened>,
    facts: &Arc<Facts>,
    asks: &Arc<GrpcAsks>,
    (hold, act): (&Cell, &Cell),
    begins: bool,
) -> Result<(Arc<Driving>, Arc<door_grpc::RunningDoor>), Failure> {
    let fs = Arc::clone(&host.fs);
    let runtime = tokio::runtime::Handle::current();
    let desk = Arc::new(Desk::new(
        RunClient::new(Arc::clone(&opened.app)),
        Arc::clone(facts),
        Arc::clone(&host.seams.clock),
        params.ask_wait,
        runtime.clone(),
    ));
    let asks_door: Arc<dyn RunnerAsks> = asks.clone();
    let keeper = Arc::new(RunDoor::new(asks_door, Arc::clone(&desk)));
    let hooks = keeper.hooks();
    let entropy = os_entropy(Arc::clone(&fs))().map_err(|e| failed("the door's key", e))?;
    let door = door_grpc::open(
        keeper,
        door_grpc::DoorSetup::new(entropy, SystemTime::now()),
    )
    .await
    .map_err(boxed)?;
    let address: DoorAddress = door.address();
    let door = Arc::new(door);

    // What the launch brings is read when the run begins and is the launch's own: the agent is given what was read and compared.
    let brought = Arc::new(OnceLock::new());
    let body = make_body(
        host,
        WorkerAt::Pipes,
        true,
        facts.clone(),
        &door,
        Some(Arc::clone(&brought)),
    );
    let reader = Reader {
        at: crate::asked::Where::of(&fs, host.env, host.places.root()),
        hooks: Some((Arc::clone(&body), hooks)),
        brought,
        noted: params.noted.clone(),
    };
    let driving = Arc::new(
        Driving::new(
            body,
            Arc::clone(facts),
            desk,
            Setting {
                worker: WorkerName::from(params.session.as_str()),
                at: WorkerAt::Pipes,
                door: address,
                grace: GRACE,
                ask_wait: params.ask_wait,
            },
            runtime,
        )
        .reading(Arc::new(reader)),
    );
    if begins {
        // Set before the run is begun: the reactor runs as soon as the event is recorded.
        driving.began();
    }
    let _ = hold.set(Arc::clone(&driving));
    let _ = act.set(Arc::clone(&driving));
    Ok((driving, door))
}

/// How long the record is given to take the stop that a signal is: the agent is ended whether it does or not.
const SIGNAL_STOP_WITHIN: Duration = Duration::from_secs(2);

/// A hang-up, Ctrl-C or a terminate is a stop. It is recorded, and the agent is ended at once whether or not the record takes it: a
/// disk with no room never keeps an agent running. The first signal is told in `signalled`; every signal is counted in the returned
/// receiver, so that whoever waits for the run's end can stop waiting for it.
fn stop_on_signals(
    opened: &Opened,
    run: &str,
    driving: &Arc<Driving>,
    signalled: &Arc<std::sync::Mutex<Option<i32>>>,
) -> Result<
    (
        tokio::task::JoinHandle<()>,
        tokio::sync::watch::Receiver<u32>,
    ),
    Failure,
> {
    use tokio::signal::unix::SignalKind;
    let kinds = [
        SignalKind::hangup(),
        SignalKind::interrupt(),
        SignalKind::terminate(),
    ];
    let heard = signal_heard(&kinds)?;
    let (client, run, driving, signalled) = (
        RunClient::new(Arc::clone(&opened.app)),
        run.to_owned(),
        Arc::clone(driving),
        Arc::clone(signalled),
    );
    let (count, counted) = tokio::sync::watch::channel(0_u32);
    let task = tokio::spawn(async move {
        let Some(number) = heard.await else { return };
        signalled
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert(number);
        count.send_modify(|n| *n += 1);
        // Later signals are heard too: the person who presses again is not made to wait for the first.
        let again = signal_heard(&kinds).ok();
        let id = uuid::Uuid::new_v5(
            &uuid::Uuid::NAMESPACE_OID,
            format!("{run}/signal").as_bytes(),
        );
        let recorded = client
            .stop_run(RunRoot::of(Uuid::from_bytes(worker_rules::run_root(&run))))
            .send(Uuid::from_bytes(*id.as_bytes()), SIGNAL_STOP_WITHIN)
            .await;
        if recorded.is_err() {
            driving.end(Ending::Stopped);
        }
        if let Some(again) = again {
            if again.await.is_some() {
                count.send_modify(|n| *n += 1);
            }
        }
    });
    Ok((task, counted))
}

/// What `waiting` comes to, or none when a signal was heard and the run's end was not on record `bound` after it (or another signal was
/// heard): a record that takes nothing does not hold the person's command for ever.
async fn until_over_or_given_up<T>(
    waiting: impl std::future::Future<Output = T>,
    mut signals: tokio::sync::watch::Receiver<u32>,
    bound: Duration,
) -> Option<T> {
    async fn heard(signals: &mut tokio::sync::watch::Receiver<u32>, at_least: u32) {
        while *signals.borrow_and_update() < at_least {
            if signals.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    }
    let given_up = async {
        heard(&mut signals, 1).await;
        tokio::select! {
            () = tokio::time::sleep(bound) => {}
            () = heard(&mut signals, 2) => {}
        }
    };
    tokio::pin!(waiting);
    tokio::select! {
        done = &mut waiting => Some(done),
        () = given_up => None,
    }
}

/// The run's life, to its answer. `refused` comes when the session says that the start was refused: a run that never began is then no
/// run to wait for.
pub async fn serve(
    params: Params,
    host: Host<'_>,
    refused: BoxFuture<'_, StartRefused>,
) -> Result<Done, Failure> {
    #[cfg(feature = "test-support")]
    super::life::ignore_the_file_size_signal();
    let fs = Arc::clone(&host.fs);
    let worker = WorkerName::from(params.session.as_str());
    // Held until this function ends; the agent does not inherit it. The daemon notices a killed runner by it.
    let _lock = worker_host::FileLocks::new(host.places.clone(), Arc::clone(&fs))
        .with_moments(Arc::clone(&host.seams.moments))
        .take(&worker)
        .map_err(boxed)?;
    let asks = Arc::new(GrpcAsks::for_session(
        Arc::clone(&fs),
        params.record.clone(),
        params.session.clone(),
    ));
    let hold = Arc::new(OnceLock::new());
    // A stop that cannot be recorded acts all the same: what it acts with is filled in once the agent's hold is made.
    let act = Cell::default();
    let acting = Arc::clone(&act);
    let opened = Arc::new(
        open_store(
            &host,
            &params,
            &hold,
            Arc::new(move || {
                if let Some(driving) = acting.get() {
                    driving.end(Ending::Stopped);
                }
            }),
        )
        .await?,
    );

    // One way out for all: whatever happens between, the application is stopped in order (a runtime that goes while it runs can leave an
    // event undone as a dead letter, though its handler did not fail), the secret files are taken away, and only then is the error handed on.
    let ran = between(&host, &params, &opened, (&hold, &act), &asks, refused).await;
    opened.app.shutdown(SESSION_WITHIN).await;
    if let Ok(home) = host.places.worker_home(&worker) {
        super::surroundings::clear_secret_files(&*host.fs, &home);
    }
    ran
}

/// What runs while the run's store is open: what an earlier runner left, the agent's door, the attachment to the daemon, the wait for the
/// end and the bounded telling. Whatever it started, it stops before it returns, on every way out.
async fn between(
    host: &Host<'_>,
    params: &Params,
    opened: &Arc<Opened>,
    (hold, act): (&Cell, &Cell),
    asks: &Arc<GrpcAsks>,
    refused: BoxFuture<'_, StartRefused>,
) -> Result<Done, Failure> {
    #[cfg(test)]
    if params.fails_when_open {
        return Err(failed("a test", "the life fails when the store is open"));
    }
    // A run that ended before is answered from what it recorded; a run that began before has lost its runner.
    let earlier = opened.events(&params.run).await?;
    let facts = Arc::new(Facts::new(
        RunClient::new(Arc::clone(&opened.app)),
        &params.run,
        true,
        Arc::clone(&host.seams.clock),
    ));
    let finished = earlier.iter().any(|e| matches!(e, RunEvent::RunEnded(_)));
    let lost = !finished && earlier.iter().any(|e| matches!(e, RunEvent::RunBegun(_)));
    if lost {
        settle_lost(host, params, &facts, &earlier).await?;
    }

    let (driving, door) = assemble(
        host,
        params,
        opened,
        &facts,
        asks,
        (hold, act),
        earlier.is_empty(),
    )
    .await?;

    // Hang-up, Ctrl-C and a terminate are a stop: the request ends, and so does the agent with all it started.
    let signalled = Arc::new(std::sync::Mutex::new(None));
    let (signals, heard) = match stop_on_signals(opened, &params.run, &driving, &signalled) {
        Ok(signals) => signals,
        Err(failure) => {
            facts.close();
            if let Ok(door) = Arc::try_unwrap(door) {
                let _ = door.stop_within(Duration::from_secs(1)).await;
            }
            return Err(failure);
        }
    };

    let (over_tx, over_rx) = tokio::sync::watch::channel(false);
    let attached = (!finished && !lost).then(|| {
        tokio::spawn(stay_attached(
            Arc::clone(asks),
            Arc::clone(opened),
            params.run.clone(),
            Arc::clone(&host.seams.clock),
            over_rx,
        ))
    });

    let waited = until_over_or_given_up(
        until_over(opened, &params.run, &facts, refused),
        heard,
        SIGNAL_RECORD_WITHIN,
    )
    .await;
    // A signal that was not answered by a record in time ended the wait: what is there is read as it stands, and the request says what
    // could not be recorded.
    let given_up = waited.is_none();
    let waited = match waited {
        Some(waited) => waited,
        None => Ok((opened.events(&params.run).await.unwrap_or_default(), None)),
    };

    // What the run has to tell the daemon is told, for a bound.
    let told = match &waited {
        _ if given_up => false,
        Ok((_, Some(_))) | Err(_) => true,
        Ok((_, None)) => tokio::time::timeout(params.tell_within, opened.app.quiet())
            .await
            .is_ok(),
    };
    let _ = over_tx.send(true);
    facts.close();
    signals.abort();
    if let Some(attached) = attached {
        attached.abort();
        let _ = attached.await;
    }
    if let Ok(door) = Arc::try_unwrap(door) {
        let _ = door.stop_within(Duration::from_secs(1)).await;
    }
    // A read that failed has left the wait without the run's end: the agent is ended and waited for before the failure is handed on. It
    // must not run on in a person's machine after the request has said that it failed.
    if waited.is_err() {
        driving.end_and_wait(Ending::Stopped).await;
    }
    let (events, start_refused) = waited?;
    let signalled = *signalled
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Ok(Done {
        events,
        refused: start_refused,
        reasons: facts.reasons(),
        signalled,
        told,
        trouble: given_up.then(|| {
            facts
                .trouble()
                .unwrap_or_else(|| "the end of the run was not on record in time".to_owned())
        }),
    })
}

/// Waits until the run says that it is over, or the session says that the start was refused (and the run never began). The events are
/// read first and the waiting is for a change: what the run has recorded is never held back by what the daemon has not yet taken.
async fn until_over(
    opened: &Opened,
    run: &str,
    facts: &Arc<Facts>,
    refused: BoxFuture<'_, StartRefused>,
) -> Result<(Vec<RunEvent>, Option<StartRefused>), Failure> {
    let mut changed = facts.changed();
    let mut refused = refused;
    let mut told: Option<StartRefused> = None;
    let mut waiting = true;
    loop {
        let events = opened.events(run).await?;
        if events.iter().any(|e| matches!(e, RunEvent::RunEnded(_))) {
            return Ok((events, None));
        }
        if let Some(why) = told.take() {
            // A start that was refused has no run: what began would have shown by now.
            if !events.iter().any(|e| matches!(e, RunEvent::RunBegun(_))) {
                return Ok((events, Some(why)));
            }
        }
        tokio::select! {
            _ = changed.changed() => {}
            why = &mut refused, if waiting => {
                waiting = false;
                told = Some(why);
            }
        }
    }
}

#[cfg(all(test, feature = "test-support"))]
#[path = "run_life.test.rs"]
mod tests;
