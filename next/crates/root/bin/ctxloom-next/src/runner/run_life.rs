//! The life of the runner of a one-off request on `run-v2`: it opens its run's store, attaches to the daemon's door with the run's key
//! and serves the run to it, waits until the run is over, tells the daemon all that is left to tell, and hands the answer on.
//!
//! In order: open the store and the agent's door; fill the hold of the reactor `agent-driver` (only a process that finds its run
//! unbegun begins it); attach; wait for `RunEnded`; wait until what the run reports is delivered, for a bound; end the parts.
//!
//! It uses no NATS: the daemon's commands arrive over the connection that this process opens, and what the run tells the daemon goes
//! over the same door as facts. What it never does: open the daemon's store, read a role or a setting, write a key into an event, a
//! log or an argument list.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use angzarr_coordinator::{
    Allowlist, Arrival, BodyKind, Credential, Exposure, Gate, Principal, Reach, Unauthenticated,
};
use angzarr_coordinator_grpc::DeclareArrival;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::command_handler_coordinator_service_server::CommandHandlerCoordinatorServiceServer;
use angzarr_embedded::markup::DomainMessage;
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{BoxFuture, Payload as _, Registry, Remote, Spawn, Time};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_embedded_serve::{edge, reads, ServedApp};
use angzarr_store_sqlite::{connect, SqliteStore};
use run_app::default_agent_driver::DefaultAgentDriver;
use run_app::{Desk, Driving, Facts, Hold, Setting};
use run_v2::default_run::DefaultRun;
use run_v2::domain::{
    BeginRun, EndRun, PostMessage, RecordAskAnswered, RunClient, RunEvent, StopRun,
};
use runner_wire::{RunnerAsks, MAX_MESSAGE};
use runner_wire_grpc::{GrpcAsks, GrpcReports};
use tonic::service::Routes;
use words_v2::domain::{Ending, TurnHow};
use worker_bus::os_entropy;
use worker_ports::{Clock, DoorAddress, WorkerAt, WorkerName};

use super::life::{make_body, Host};
use super::run_door::RunDoor;
use super::store;
use crate::error::{boxed, Failure, NextError};

type Shop = App<Arc<SqliteStore>>;

/// How long an ask of the agent waits for an answer before the run declines it: five minutes, a setting of the program `[inferred]`.
pub const ASK_WAIT: Duration = Duration::from_secs(300);
/// What a stop gives the agent to go before it is ended by force.
const GRACE: Duration = Duration::from_secs(10);
/// How long a call to the daemon's session is given.
const SESSION_WITHIN: Duration = Duration::from_secs(10);
/// How long a one-off request waits, at its end, for the daemon to take what the run has to tell. A request does not wait for ever for a
/// daemon that is away: what is left stays in the run's own store.
const TELL_WITHIN: Duration = Duration::from_secs(10);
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
    /// How long an ask waits for the person: [`ASK_WAIT`].
    pub ask_wait: Duration,
}

impl Params {
    pub fn new(run: &str, session: &str, record: PathBuf, directory: PathBuf) -> Params {
        Params {
            run: run.to_owned(),
            session: session.to_owned(),
            record,
            directory,
            ask_wait: ASK_WAIT,
        }
    }

    /// An ask waits `wait` for an answer.
    #[must_use]
    pub fn asking_for(mut self, wait: Duration) -> Params {
        self.ask_wait = wait;
        self
    }
}

/// An ask that nobody answered in time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unanswered {
    pub call: String,
    pub tool: String,
    pub input: String,
}

/// What came of the request: the events of its run, from which its answer and its end are read.
#[derive(Clone, Debug)]
pub struct Done {
    pub events: Vec<RunEvent>,
}

impl Done {
    /// What the agent answered: the text of the turn that was completed, if one was.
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

/// The run's App, served to the daemon that attaches, and the pieces to serve it again at each attachment.
struct Opened {
    app: Arc<Shop>,
    store: Arc<SqliteStore>,
    hold: Hold,
}

#[expect(
    clippy::disallowed_methods,
    reason = "the runner is the one writer of its run's own store"
)]
async fn open_store(
    host: &Host<'_>,
    params: &Params,
    hold: &Hold,
    reports: GrpcReports,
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
            driving: hold.clone(),
        },
    )
    .map_err(|e| failed("the agent-driver", e))?;
    // What the policy tells the session goes to the daemon over the runner's own connection, as the run's key says.
    registry
        .remote("session", Remote::new(reports).limit(SESSION_WITHIN))
        .map_err(|e| failed("the session", e))?;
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
        app: Arc::new(app),
        store: sqlite,
        hold: hold.clone(),
    })
}

impl Opened {
    /// What the daemon is served at each attachment: the run, behind the gate that lets it send its wishes.
    fn routes(&self, run: &str) -> Routes {
        let spawn: Arc<dyn Spawn> = Arc::new(TokioSpawn::current());
        let time: Arc<dyn Time> = Arc::new(TokioTime::new());
        let served = edge(
            ServedApp::new(Arc::clone(&self.app)),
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

    async fn events(&self, run: &str) -> Vec<RunEvent> {
        self.app
            .events(&run_cover(run))
            .await
            .unwrap_or_default()
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .filter_map(|any| RunEvent::from_any(any).ok())
            .collect()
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

/// The run's life, to its answer.
pub async fn serve(params: Params, host: Host<'_>) -> Result<Done, Failure> {
    let fs = Arc::clone(&host.fs);
    let asks = Arc::new(GrpcAsks::for_session(
        Arc::clone(&fs),
        params.record.clone(),
        params.session.clone(),
    ));
    let reports = GrpcReports::for_session(
        Arc::clone(&fs),
        params.record.clone(),
        params.session.clone(),
    );
    let hold = Hold::default();
    let opened = Arc::new(open_store(&host, &params, &hold, reports).await?);
    let runtime = tokio::runtime::Handle::current();

    // A run that ended before is answered from what it recorded; a run that began before has lost its runner and its agent.
    let earlier = opened.events(&params.run).await;
    let facts = Arc::new(Facts::new(
        RunClient::new(Arc::clone(&opened.app)),
        &params.run,
        true,
    ));
    let finished = earlier.iter().any(|e| matches!(e, RunEvent::RunEnded(_)));
    if !finished && earlier.iter().any(|e| matches!(e, RunEvent::RunBegun(_))) {
        // [inferred] The run's agent ended with its runner (its input is a pipe that this process held); the run is settled as lost.
        let _ = facts.end_now(Ending::RunnerLost).await;
    }

    let desk = Arc::new(Desk::new(
        RunClient::new(Arc::clone(&opened.app)),
        &params.run,
        Arc::clone(&host.seams.clock),
        params.ask_wait,
        runtime.clone(),
    ));
    let asks_door: Arc<dyn RunnerAsks> = asks.clone();
    let keeper = Arc::new(RunDoor::new(asks_door, Arc::clone(&desk)));
    let entropy = os_entropy(Arc::clone(&fs))().map_err(|e| failed("the door's key", e))?;
    let door = door_grpc::open(
        keeper,
        door_grpc::DoorSetup::new(entropy, SystemTime::now()),
    )
    .await
    .map_err(boxed)?;
    let address: DoorAddress = door.address();
    let door = Arc::new(door);

    let body = make_body(&host, WorkerAt::Pipes, true, facts.clone(), &door, None);
    let driving = Arc::new(Driving::new(
        body,
        Arc::clone(&facts),
        Arc::clone(&desk),
        Setting {
            worker: WorkerName::from(params.session.as_str()),
            at: WorkerAt::Pipes,
            door: address,
            grace: GRACE,
            ask_wait: params.ask_wait,
            // [inferred] The start's launch does not say whether the person agreed to the project: the agent is started without the
            // project's own settings.
            trusted: false,
        },
        runtime,
    ));
    if earlier.is_empty() {
        // Set before the run is begun: the reactor runs as soon as the event is recorded.
        driving.began();
    }
    hold.fill(Arc::clone(&driving));

    let (over_tx, over_rx) = tokio::sync::watch::channel(false);
    let attached = tokio::spawn(stay_attached(
        Arc::clone(&asks),
        Arc::clone(&opened),
        params.run.clone(),
        Arc::clone(&host.seams.clock),
        over_rx,
    ));

    let events = until_over(&opened, &params.run, &facts).await;

    // What the run has to tell the daemon is told, for a bound.
    let _ = tokio::time::timeout(TELL_WITHIN, opened.app.quiet()).await;
    let _ = over_tx.send(true);
    attached.abort();
    let _ = attached.await;
    if let Ok(home) = host
        .places
        .worker_home(&WorkerName::from(params.session.as_str()))
    {
        super::surroundings::clear_secret_files(&*host.fs, &home);
    }
    if let Ok(door) = Arc::try_unwrap(door) {
        let _ = door.stop_within(Duration::from_secs(1)).await;
    }
    opened.app.shutdown(SESSION_WITHIN).await;
    Ok(Done { events })
}

/// Waits until the run says that it is over.
async fn until_over(opened: &Opened, run: &str, facts: &Arc<Facts>) -> Vec<RunEvent> {
    let mut changed = facts.changed();
    loop {
        // What the reactors and the policy cause is on record when the application is quiet.
        opened.app.quiet().await;
        let events = opened.events(run).await;
        if events.iter().any(|e| matches!(e, RunEvent::RunEnded(_))) {
            return events;
        }
        let _ = changed.changed().await;
    }
}

#[cfg(all(test, feature = "test-support"))]
#[path = "run_life.test.rs"]
mod tests;
