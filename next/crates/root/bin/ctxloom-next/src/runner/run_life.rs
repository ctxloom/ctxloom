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
use run_app::{Desk, Driving, DrivingSetting, Facts, Held, Readout, Reading};
use run_v2::default_run::DefaultRun;
use session::domain::{SessionClient, SessionRoot};
use run_v2::domain::{
    BeginRun, EndRun, PostMessage, RecordAskAnswered, RunClient, RunEvent, RunRoot, StopRun,
};
use runner_wire::{RunnerAsks, MAX_MESSAGE};
use runner_wire_grpc::{GrpcAsks, GrpcProjector, GrpcReports};
use tonic::service::Routes;
use words_v2::domain::{Ending, Launch, TurnHow};
use daemon_node::held;
use crate::entropy::os_entropy;
use worker_ports::{DoorAddress, RunnerLock as _, WorkerAt, WorkerName};

use super::brought::{Brought, Check};
use super::guide::{Guide, Guides};
use super::host::{leftovers, make_body, signal_heard, Host};
use super::record::RunLog;
use super::run_door::RunDoor;
use super::take_over::{take_over, Cleared, Current, Handover, Life, Shared, Target};
use crate::error::{boxed, Failure, NextError};

pub(super) type Shop = App<Arc<SqliteStore>>;
/// The hold of the agent as the reactor and the process have it: filled once.
pub(super) type Cell = Arc<OnceLock<Arc<Driving>>>;

/// How long an ask of the agent waits for an answer before the run declines it: five minutes, a setting of the program `[inferred]`.
pub const ASK_WAIT: Duration = Duration::from_secs(300);
/// What a stop gives the agent to go before it is ended by force.
const GRACE: Duration = Duration::from_secs(10);
/// What an agent of a runner that was lost is given to go.
const LEFTOVER_GRACE: Duration = Duration::from_secs(10);
/// Reached when a runner that settles a run begins: a test kills or holds it here.
pub const SETTLING: worker_ports::Moment = worker_ports::Moment::new("runner-settling");
/// A runner that has its start and has not yet looked at its lock: a test kills a command here.
pub const BEFORE_LOCK: worker_ports::Moment = worker_ports::Moment::new("runner-before-lock");
/// A clear that she typed is on record in the run before, and the run that goes on is not begun: a test holds her command here, or
/// signals it.
pub const CLEARED: worker_ports::Moment = worker_ports::Moment::new("runner-cleared");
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
    /// Started by the daemon for a child: the run does not end with its first turn, it waits for messages and ends as the run says; and a
    /// lock that another runner holds is waited for, unless that runner serves this very run.
    pub child: bool,
    /// The person's own command at her terminal: the program has her terminal, Ctrl-C is the program's, a hang-up or a terminate is a
    /// stop, and a lock that another runner holds is waited for (and said).
    pub terminal: bool,
    /// Told that the run is lost: it begins nothing, ends an agent that was left, and records the end of the run, also of one that never
    /// began.
    pub settles: bool,
    /// Until when this start is waited for, in whole seconds of ctxloom's clock: a runner that is late leaves, and one that waits for the
    /// lock of the run before waits no longer. `0`: no time is named.
    pub until: i64,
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
            child: false,
            terminal: false,
            settles: false,
            until: 0,
            #[cfg(test)]
            fails_when_open: false,
            #[cfg(test)]
            fails_reading_when_agent_is_up: false,
        }
    }

    /// The runner of a worker of hers, in her own command at her terminal.
    #[must_use]
    pub fn at_a_terminal(mut self) -> Params {
        self.terminal = true;
        self
    }

    /// Whether the run is waited for by itself: it ends as the run says, not with its first turn.
    fn lives_on(&self) -> bool {
        self.child || self.terminal
    }

    fn at(&self) -> WorkerAt {
        if self.terminal {
            WorkerAt::Terminal
        } else {
            WorkerAt::Pipes
        }
    }

    /// The runner of a child, started by the daemon.
    #[must_use]
    pub fn of_a_child(mut self) -> Params {
        self.child = true;
        self
    }

    /// [`Params::of_a_child`] when `yes`.
    #[must_use]
    pub fn of_a_child_if(self, yes: bool) -> Params {
        if yes {
            self.of_a_child()
        } else {
            self
        }
    }

    /// [`Params::settling`] when `yes`.
    #[must_use]
    pub fn settling_if(self, yes: bool) -> Params {
        if yes {
            self.settling()
        } else {
            self
        }
    }

    /// The start's time is over at `until` (seconds of ctxloom's clock).
    #[must_use]
    pub fn until(mut self, until: i64) -> Params {
        self.until = until;
        self
    }

    /// The runner that settles a run that was lost.
    #[must_use]
    pub fn settling(mut self) -> Params {
        self.settles = true;
        self
    }

    /// The name that the session has among the worker's files.
    pub(super) fn worker(&self) -> WorkerName {
        held::place_of(&self.session)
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

    /// What the program said of why it could not start or has gone, as the run's end holds it.
    pub fn reason(&self) -> String {
        self.events
            .iter()
            .find_map(|e| match e {
                RunEvent::RunEnded(ended) => Some(ended.reason.clone()),
                _ => None,
            })
            .unwrap_or_default()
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

pub(super) fn failed(what: &str, e: impl std::fmt::Display) -> Failure {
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

/// The folder of the worker's home, as it was given when the reader was made.
struct WorkerHome(PathBuf);

/// The folders of the run stores of the runs before this one, the nearest first, as they were given when the reader was made.
struct EarlierRuns(Vec<PathBuf>);

/// What reads the servers and the guards of a launch from the library, as the launch finds it now, and compares them with what was
/// judged. What it read is kept for the launch itself: the agent is given that, and nothing that was not compared.
struct Reader {
    fs: Arc<dyn file_system::Fs>,
    worker: WorkerName,
    home: Option<WorkerHome>,
    /// The folders of the run stores that hold the runs before this one, the nearest first: where the servers of the start before are read.
    earlier: EarlierRuns,
    at: crate::asked::Where,
    /// What the agent's box is made of, where the launch puts it in one: shared with the launcher.
    boxed: crate::container::SharedSetup,
    /// Where a start in a container is made from; none where a test's reader has none.
    whereabouts: Option<super::boxed::Whereabouts>,
    /// What the person was told already of the start.
    noted: Noted,
}

/// What the person was told already of the start, as it was given when the reader was made: it never changes.
pub(super) struct Noted(pub(super) Vec<String>);

impl Reader {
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
    fn begun(&self, launch: &Launch) {
        // What the start says is missing, and the person was not told when the session was opened (what the companions could not bring):
        // said here, on the standard error that the person's process shares.
        for note in launch.missing.iter().filter(|n| !self.noted.0.contains(n)) {
            crate::tell::tell!("{}", worker_cli::plain::line(note));
        }
    }

    /// What the conversation that the run goes on with holds of the guidance: its own file's word, by name and content id, the system prompt
    /// that it began with and what hooks gave it since its last compaction. What the conversation's earlier start had of servers and this has
    /// not is told with it. A run with no conversation, or one that cannot be read, holds nothing: the launch's guidance is what the agent has.
    fn holds_of(&self, launch: &Launch) -> run_app::Holds {
        let (Some(home), false) = (&self.home, launch.conversation.is_empty()) else {
            return run_app::Holds::default();
        };
        let at = engine_ports::ConversationAt {
            worker: self.worker.to_string(),
            home: home.0.clone(),
            directory: PathBuf::from(&launch.opening.directory),
            conversation: launch.conversation.clone(),
        };
        let program = crate::programs::chosen();
        if !program.conversation_is_there(Arc::clone(&self.fs), crate::programs::lent(), &at) {
            return run_app::Holds::default();
        }
        let Some(held) = program
            .conversations(Arc::clone(&self.fs), crate::programs::lent())
            .guidance_held(&at)
        else {
            return run_app::Holds::default();
        };
        let id = |block: &str| crate::session_making::id_of(block);
        let now: Vec<&str> = launch.servers.iter().map(|s| s.name.as_str()).collect();
        run_app::Holds {
            from_conversation: true,
            from_start: loadout::guidance::blocks_in(&held.prompt)
                .into_iter()
                .map(|(name, block)| (name, id(&block)))
                .collect(),
            by_hooks: loadout::guidance::held_by_hooks(&held.hooks)
                .into_iter()
                .map(|(name, block)| (name, block.map(|b| id(&b)).unwrap_or_default()))
                .collect(),
            // The servers of the start before are those that the run before was prepared with, by its own record: the home's file of them
            // is cleared when a run ends, since it can hold a secret.
            gone: super::earlier_run::servers_of_last_run_blocking(
                &self.fs,
                &self.earlier.0,
                &launch.run,
            )
            .unwrap_or_default()
            .into_iter()
            .filter(|name| !now.contains(&name.as_str()))
            .collect(),
        }
    }

    fn read(&self, launch: &Launch) -> Readout {
        // The entries of the servers are read from the place the start was judged from, and with what her settings left out of the role.
        let libraries = self.at.libraries(&launch.library_home);
        let mut brought = Brought::of_launch(libraries, launch);
        let mut differs = Self::compare(&brought);
        if !differs.is_empty() && !launch.servers.is_empty() {
            // A server that a companion brought is in no file: the companion that brought it is asked once more, and what it brings
            // now is compared with what was judged by its content id.
            let wants = crate::asked::Wants {
                role: &launch.opening.role,
                folder: &launch.opening.project,
                trusted: launch.trusted,
                library_home: &launch.library_home,
            };
            if let Ok(gathered) = crate::asked::gather(&self.at, &wants) {
                brought = brought.with(gathered.held);
                differs = Self::compare(&brought);
            }
        }
        // A launch that puts its agent in a container says what the box is made of: the launcher looks here.
        if !launch.place.image.is_empty() {
            if let Some(whereabouts) = &self.whereabouts {
                let _ = self.boxed.set(whereabouts.start_for(launch));
            }
        }
        // What was read goes with the start, in its order, and is used in that one step.
        Readout {
            differs,
            read: Some(worker_ports::Read(Arc::new(brought))),
        }
    }

    fn resumable(&self, launch: &Launch) -> bool {
        let Some(home) = &self.home else {
            return true;
        };
        let at = engine_ports::ConversationAt {
            worker: self.worker.to_string(),
            home: home.0.clone(),
            directory: PathBuf::from(&launch.opening.directory),
            conversation: launch.conversation.clone(),
        };
        crate::programs::chosen().conversation_is_there(
            Arc::clone(&self.fs),
            crate::programs::lent(),
            &at,
        )
    }

    /// What the conversation `conversation` holds of one message that an earlier run was passed: the agent knows it, and is not given it
    /// again. Asked when the message is handed over, and not before the launch; one that the conversation does not show, or that cannot be
    /// asked, is given as new.
    fn holds(&self, directory: &str, conversation: &str, id: &str) -> Held {
        let Some(home) = &self.home else {
            return Held::default();
        };
        if conversation.is_empty() {
            return Held::default();
        }
        let at = engine_ports::ConversationAt {
            worker: self.worker.to_string(),
            home: home.0.clone(),
            directory: PathBuf::from(directory),
            conversation: conversation.to_owned(),
        };
        // A conversation that cannot be resumed (its last line torn by a kill) is not the one the program starts with: it starts an empty
        // one, which holds nothing, so the message is given.
        if !crate::programs::chosen().conversation_is_there(
            Arc::clone(&self.fs),
            crate::programs::lent(),
            &at,
        ) {
            return Held::default();
        }
        let conversations =
            crate::programs::chosen().conversations(Arc::clone(&self.fs), crate::programs::lent());
        let asked = [worker_ports::MessageId::from(id)];
        let settled = worker_runner::settle(&*conversations, &at, &asked);
        let held = !settled.held.is_empty();
        Held {
            held,
            answered: held && settled.turn == worker_runner::TurnAfter::Over,
        }
    }

    fn last_turn_open(&self, launch: &Launch) -> bool {
        let Some(home) = &self.home else {
            return false;
        };
        let at = engine_ports::ConversationAt {
            worker: self.worker.to_string(),
            home: home.0.clone(),
            directory: PathBuf::from(&launch.opening.directory),
            conversation: launch.conversation.clone(),
        };
        crate::programs::chosen()
            .conversations(Arc::clone(&self.fs), crate::programs::lent())
            .last_turn_open(&at)
    }
}

/// How long an ask waits, read from the run's own record at each ask: what the start of the run was judged with.
pub(super) struct RecordedAskTime {
    pub(super) opened: Arc<Opened>,
    pub(super) run: String,
}

impl run_app::AskTime for RecordedAskTime {
    fn of_the_end(&self, call: &str) -> BoxFuture<'_, Option<run_app::Settled>> {
        let call = call.to_owned();
        Box::pin(async move {
            let events = self.opened.events(&self.run).await.ok()?;
            events.into_iter().find_map(|e| match e {
                RunEvent::AskEnded(a) if a.call == call => Some(run_app::Settled {
                    how: a.how,
                    option: a.option,
                }),
                _ => None,
            })
        })
    }

    fn of_the_start(&self) -> BoxFuture<'_, Option<Duration>> {
        Box::pin(async move {
            let events = self.opened.events(&self.run).await.ok()?;
            events.iter().find_map(|e| match e {
                RunEvent::RunBegun(b) if b.launch.waits.ask > 0 => {
                    Some(Duration::from_secs(u64::from(b.launch.waits.ask)))
                }
                _ => None,
            })
        })
    }
}

/// The run's App, served to the daemon that attaches, and the pieces to serve it again at each attachment.
pub(super) struct Opened {
    #[cfg(test)]
    fails_reading_when_agent_is_up: bool,
    pub(super) app: Arc<Shop>,
    store: Arc<SqliteStore>,
    act_on_stop: Arc<dyn Fn() + Send + Sync>,
    /// What the runner has to say of its own work while the agent runs (RUN-TERMINAL-005).
    log: Arc<RunLog>,
}

#[expect(
    clippy::disallowed_methods,
    reason = "the runner is the one writer of its run's own store"
)]
pub(super) async fn open_store(
    host: &Host<'_>,
    params: &Params,
    hold: &Cell,
    act_on_stop: Arc<dyn Fn() + Send + Sync>,
    log: &Arc<RunLog>,
) -> Result<Opened, Failure> {
    let worker = params.worker();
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
    registry
        .with(run_v2::adapters::Run(DefaultRun::default()))
        .map_err(|e| failed("the run", e))?;
    registry
        .with(run_app::adapters::ToDaemon(
            run_app::default_to_daemon::DefaultToDaemon,
        ))
        .map_err(|e| failed("the report to the daemon", e))?;
    registry
        .with(run_app::adapters::AgentDriver(DefaultAgentDriver {
            driving: Arc::clone(hold),
        }))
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
    // What a turn answered, or had taken and was cut, goes straight to the worker of the run, over the same connection.
    registry
        .remote(
            "worker",
            Remote::new(GrpcReports::for_session(
                Arc::clone(&host.fs),
                params.record.clone(),
                params.session.clone(),
            ))
            .limit(SESSION_WITHIN),
        )
        .map_err(|e| failed("the worker", e))?;
    // The list, the transcript and the inbox of the daemon follow the run over the same door: each is a handler of the daemon, called by name.
    for name in session_views::NAMES {
        registry
            .described_projector(
                ComponentDescriptor {
                    name: name.to_owned(),
                    program_version: "1".to_owned(),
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
    let alert = log.alert();
    let app = App::builder(
        Arc::clone(&sqlite),
        registry,
        // The one clock that ctxloom reads stamps the run's events, as it does the daemon's: the deadlines that the run is given are its.
        run_app::Stamped::new(Arc::clone(&host.seams.clock)),
    )
    .spawn_on(Arc::new(TokioSpawn::current()))
    .exposed(Exposure::new([("run", Reach::Loopback)]))
    .retry_on(super::record::held_retry())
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
        log: Arc::clone(log),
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
    pub(super) async fn events(&self, run: &str) -> Result<Vec<RunEvent>, Failure> {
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
pub(super) async fn stay_attached(
    asks: Arc<GrpcAsks>,
    opened: Arc<Opened>,
    run: String,
    over: tokio::sync::watch::Receiver<bool>,
) {
    while !*over.borrow() {
        let _ = asks.attach(opened.routes(&run)).await;
        // The machine's own time, not ctxloom's clock: how soon a runner knocks again at a daemon that is away is no time of the domain,
        // and a clock that a test holds must not hold it.
        tokio::select! {
            () = tokio::time::sleep(ATTACH_AGAIN) => {}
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

/// What came of ending what an earlier runner left.
enum Left {
    /// Nothing is left of it.
    Ended,
    /// The old agent still runs and cannot be ended: where it runs.
    Runs(String),
}

/// Ends the agent that an earlier runner of this worker left, with all it started.
fn end_left(host: &Host<'_>, params: &Params) -> Result<Left, Failure> {
    let worker = params.worker();
    let home = host.places.worker_home(&worker).map_err(boxed)?;
    match leftovers(host).end_all(&home, LEFTOVER_GRACE) {
        Ok(_) => Ok(Left::Ended),
        Err(worker_runner::Leftover::CannotEnd(cannot)) => Ok(Left::Runs(format!(
            "process {} on this machine: {}",
            cannot.pid, cannot.ext_err_txt
        ))),
        Err(other) => Err(failed("the agent of the runner before", other)),
    }
}

/// What the runner says to the session, over the record of its run: the facts that the page lets it say of its own session.
fn session_client(host: &Host<'_>, params: &Params) -> SessionClient {
    SessionClient::new(GrpcReports::for_session(
        Arc::clone(&host.fs),
        params.record.clone(),
        params.session.clone(),
    ))
}

fn session_root(params: &Params) -> SessionRoot {
    SessionRoot::of(Uuid::from_bytes(worker_rules::session_root(
        &params.session,
    )))
}

/// The old agent cannot be ended: the session is told so, and nothing starts before the person has resumed and it has gone.
async fn tell_not_settled(host: &Host<'_>, params: &Params, log: &RunLog, place: String) {
    let told = session_client(host, params)
        .record_not_settled(session_root(params))
        .run(params.run.clone())
        .r#where(place.clone())
        .send_with(
            angzarr_embedded::SendOptions::new(format!("{}/not-settled", params.run).as_str())
                .within(SESSION_WITHIN),
        )
        .await;
    if let Err(e) = told {
        // Into the run's log: no person is there for a runner that settles (RUN-TERMINAL-005).
        log.say(&format!(
            "runner: it could not be told to the daemon that {} cannot be settled ({place}): {e}",
            params.run
        ));
    }
}

/// The run's store cannot be opened: the end of the run is told all the same, with the damage: the file that cannot be read, and the
/// words of the error.
async fn tell_damaged(host: &Host<'_>, params: &Params, log: &RunLog, file: &str, problem: &str) {
    let told = session_client(host, params)
        .record_run_ended(session_root(params))
        .run(params.run.clone())
        .how(Ending::RunnerLost)
        .code(0)
        .signal(0)
        .goes_on_as(String::new())
        .store_damaged(true)
        .unreadable(file.to_owned())
        .problem(problem.to_owned())
        .limit_until(angzarr_embedded::Timestamp::UNIX_EPOCH)
        .differs(Vec::new())
        .left(false)
        .turn_completed(false)
        .turn_cut(false)
        .when(run_app::timestamp(host.seams.clock.now()))
        .send_with(
            angzarr_embedded::SendOptions::new(format!("{}/damaged", params.run).as_str())
                .within(SESSION_WITHIN),
        )
        .await;
    if let Err(e) = told {
        log.say(&format!(
            "runner: it could not be told to the daemon that the store of {} is damaged: {e}",
            params.run
        ));
    }
}

fn nothing_to_do() -> Done {
    Done {
        events: Vec::new(),
        refused: None,
        signalled: None,
        told: true,
        trouble: None,
    }
}

/// A run that was begun and has not ended, found by a runner that did not begin it: its agent may still run, and is ended, with all it
/// started, first; the turn that it had is cut; the run is lost. `Left::Runs` if the agent cannot be ended.
async fn settle_lost(host: &Host<'_>, params: &Params, facts: &Facts) -> Result<Left, Failure> {
    host.seams.moments.reached(SETTLING);
    match end_left(host, params)? {
        Left::Ended => {}
        runs @ Left::Runs(_) => return Ok(runs),
    }
    facts
        .lost()
        .await
        .map_err(|e| failed("the end of the run", e))?;
    Ok(Left::Ended)
}

/// What is done before a run's agent is started: a run that lost its runner is settled; a new run of a child ends what the runs of its
/// session before it left. `true`: the old agent cannot be ended, the session is told so, and nothing starts.
async fn before_the_start(
    host: &Host<'_>,
    params: &Params,
    facts: &Facts,
    earlier: &[RunEvent],
    lost: bool,
    log: &RunLog,
) -> Result<bool, Failure> {
    let left = if lost {
        settle_lost(host, params, facts).await?
    } else if params.lives_on() && earlier.is_empty() {
        end_left(host, params)?
    } else {
        Left::Ended
    };
    match left {
        Left::Ended => Ok(false),
        Left::Runs(place) => {
            tell_not_settled(host, params, log, place).await;
            Ok(true)
        }
    }
}

/// What the body does when she types a clear: what is asked waits for the run that goes on, the run before ends as cleared, and the loop
/// that waits is told to make the run that goes on. A clear that was told before (the hook tried again with the same call) makes nothing.
fn on_clear(
    current: Arc<Current>,
    handover: Arc<Handover>,
    guides: Arc<Guides>,
    runtime: tokio::runtime::Handle,
    cleared: tokio::sync::mpsc::UnboundedSender<(
        worker_ports::ConversationId,
        worker_ports::Process,
    )>,
) -> worker_runner::ClearSink {
    Arc::new(move |conversation, process| {
        guides.hold();
        if let Some(old) = current.hold() {
            if handover.clear(&runtime, &old, &conversation.to_string()) == Cleared::Repeat {
                let _ = runtime.block_on(current.release(old));
                guides.unhold();
                return;
            }
        }
        let _ = cleared.send((conversation, process));
    })
}

/// What a start in a container is made from, on what the host has.
fn whereabouts_of(host: &Host<'_>, params: &Params) -> super::boxed::Whereabouts {
    super::boxed::Whereabouts {
        fs: Arc::clone(&host.fs),
        places: host.places.clone(),
        env: crate::real::copy_of(host.env),
        at: crate::asked::Where::of(&host.fs, host.env, host.places.root()),
        worker: params.worker(),
        home: host.places.worker_home(&params.worker()).ok(),
        stand_in: super::boxed::stand_in_of(host),
        moments: Arc::clone(&host.seams.moments),
        record: params.record.clone(),
    }
}

/// The agent's door and the hold of the agent: what the reactor `agent-driver` acts with, and the door that the agent calls back.
async fn assemble(
    host: &Host<'_>,
    params: &Params,
    opened: &Arc<Opened>,
    facts: &Arc<Facts>,
    asks: &Arc<GrpcAsks>,
    (hold, act, in_box): (&Cell, &Cell, &crate::container::SharedSetup),
    begins: bool,
) -> Result<Assembled, Failure> {
    let fs = Arc::clone(&host.fs);
    let runtime = tokio::runtime::Handle::current();
    let desk = Arc::new(Desk::new(
        RunClient::new(Arc::clone(&opened.app)),
        Arc::clone(facts),
        Arc::clone(&host.seams.clock),
        params.ask_wait,
        Arc::new(RecordedAskTime {
            opened: Arc::clone(opened),
            run: params.run.clone(),
        }),
        runtime.clone(),
    ));
    let asks_door: Arc<dyn RunnerAsks> = asks.clone();
    let keeper = Arc::new(RunDoor::new(asks_door, Arc::clone(&desk)));
    let hooks = keeper.hooks();
    let door_keeper = Arc::clone(&keeper);
    let guides = Arc::new(Guides::new(Arc::new(Guide::new(
        Arc::clone(opened),
        Arc::clone(facts),
        crate::asked::Where::of(&fs, host.env, host.places.root()),
    ))));
    let entropy = os_entropy(Arc::clone(&fs))().map_err(|e| failed("the door's key", e))?;
    let door = door_grpc::open(
        keeper,
        door_grpc::DoorSetup::new(entropy, SystemTime::now()),
    )
    .await
    .map_err(boxed)?;
    let address: DoorAddress = door.address();
    let door = Arc::new(door);

    let current = Arc::new(Current::new(Arc::clone(facts)));
    let handover = Arc::new(Handover::of(host));
    let body = make_body(
        host,
        params.at(),
        !params.lives_on(),
        current.clone(),
        &door,
        Arc::clone(in_box),
    );
    // A clear that she types at the terminal is the take-over of a new run. It is on record in the run that is cleared where the program
    // reports it, before the hook is answered, and what the body hears from then on is kept for the run that goes on; the loop that
    // waits is told only to make that run.
    let (cleared, clears) = tokio::sync::mpsc::unbounded_channel();
    if params.terminal {
        body.when_cleared(on_clear(
            Arc::clone(&current),
            Arc::clone(&handover),
            Arc::clone(&guides),
            runtime.clone(),
            cleared,
        ));
    }
    let reader = Reader {
        at: crate::asked::Where::of(&fs, host.env, host.places.root()),
        fs,
        worker: params.worker(),
        home: host
            .places
            .worker_home(&params.worker())
            .ok()
            .map(WorkerHome),
        earlier: EarlierRuns(super::earlier_run::run_dirs(host.places, &params.worker())),
        boxed: Arc::clone(in_box),
        whereabouts: Some(whereabouts_of(host, params)),
        noted: Noted(params.noted.clone()),
    };
    let _ = hooks.set(Arc::new(super::body_hooks::BodyHooks(
        Arc::clone(&body),
        Arc::clone(&guides),
    )));
    let driving = Arc::new(
        Driving::new(
            body as Arc<dyn worker_ports::AgentBody>,
            Arc::clone(facts),
            desk,
            DrivingSetting {
                worker: params.worker(),
                at: params.at(),
                door: address,
                grace: GRACE,
                ask_wait: params.ask_wait,
            },
            runtime,
        )
        .reading(Arc::new(reader)),
    );
    if begins {
        // Set before the run is begun: the reactor runs as soon as the event is recorded. A process that did not begin the run has none,
        // and its reactor acts in nothing.
        let _ = hold.set(Arc::clone(&driving));
    }
    let _ = act.set(Arc::clone(&driving));
    Ok(Assembled {
        driving,
        door,
        guides,
        keeper: door_keeper,
        current,
        handover,
        clears,
    })
}

/// What `assemble` made: the hold of the agent, its door, what the next run is switched over with, and the clears that she types.
struct Assembled {
    driving: Arc<Driving>,
    door: Arc<door_grpc::RunningDoor>,
    /// What answers the hooks that ask for guidance, for the run that is the agent's now.
    guides: Arc<Guides>,
    keeper: Arc<RunDoor>,
    current: Arc<Current>,
    handover: Arc<Handover>,
    clears:
        tokio::sync::mpsc::UnboundedReceiver<(worker_ports::ConversationId, worker_ports::Process)>,
}

/// At her terminal, a program that ends by the hang-up has been stopped by it, whichever of her command and the program the system's
/// hang-up reached first: the terminal that no longer is one is how the command knows that it is closed and not the program alone.
pub(super) fn watch_the_terminal(facts: &Facts, params: &Params) {
    if params.terminal {
        facts.terminal_is_gone_when(Arc::new(|| {
            !std::io::IsTerminal::is_terminal(&std::io::stdin())
        }));
    }
}

/// How long the record is given to take the stop that a signal is: the agent is ended whether it does or not.
const SIGNAL_STOP_WITHIN: Duration = Duration::from_secs(2);

/// A hang-up, Ctrl-C or a terminate is a stop. It is recorded, and the agent is ended at once whether or not the record takes it: a
/// disk with no room never keeps an agent running. The first signal is told in `signalled`; every signal is counted in the returned
/// receiver, so that whoever waits for the run's end can stop waiting for it.
fn stop_on_signals(
    terminal: bool,
    target: &Arc<std::sync::Mutex<Target>>,
    signalled: &Arc<std::sync::Mutex<Option<i32>>>,
) -> Result<
    (
        tokio::task::JoinHandle<()>,
        tokio::sync::watch::Receiver<u32>,
    ),
    Failure,
> {
    use tokio::signal::unix::SignalKind;
    // At her terminal Ctrl-C is the program's: it is heard and left alone, so that it does not end this command.
    let kinds: Vec<SignalKind> = if terminal {
        vec![SignalKind::hangup(), SignalKind::terminate()]
    } else {
        vec![
            SignalKind::hangup(),
            SignalKind::interrupt(),
            SignalKind::terminate(),
        ]
    };
    let leave_ctrl_c_alone = terminal
        .then(|| tokio::signal::unix::signal(SignalKind::interrupt()))
        .transpose()
        .map_err(|e| failed("the signals", e))?;
    let heard = signal_heard(&kinds)?;
    let (target, signalled) = (Arc::clone(target), Arc::clone(signalled));
    let (count, counted) = tokio::sync::watch::channel(0_u32);
    let task = tokio::spawn(async move {
        let _ctrl_c = leave_ctrl_c_alone;
        let Some(number) = heard.await else { return };
        signalled
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert(number);
        count.send_modify(|n| *n += 1);
        // Later signals are heard too: the person who presses again is not made to wait for the first.
        let again = signal_heard(&kinds).ok();
        // The run that is current when the signal comes is the one that is stopped: a clear that she typed may have gone on in another.
        let (app, run, driving) = {
            let held = target
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (
                Arc::clone(&held.app),
                held.run.clone(),
                Arc::clone(&held.driving),
            )
        };
        let client = RunClient::new(app);
        let id = uuid::Uuid::new_v5(
            &uuid::Uuid::NAMESPACE_OID,
            format!("{run}/signal").as_bytes(),
        );
        let recorded = client
            .stop_run(RunRoot::of(Uuid::from_bytes(worker_rules::run_root(&run))))
            .send_with(
                angzarr_embedded::SendOptions::new(Uuid::from_bytes(*id.as_bytes()))
                    .within(SIGNAL_STOP_WITHIN),
            )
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

/// The runner's lock, with what the holder says of itself written beside it. A runner of a child that finds the lock held waits for the
/// holder to let go, until its start's time is over, and leaves at once if the holder serves this very run: a second process for the same
/// run does nothing, one for a later run waits for the one before. It leaves too when the record of its run is gone (the run is over
/// and its key taken back). `None`: this runner has nothing to do.
async fn take_the_lock(
    host: &Host<'_>,
    params: &Params,
) -> Result<Option<worker_ports::Held>, Failure> {
    let worker = params.worker();
    host.seams.moments.reached(BEFORE_LOCK);
    let locks = worker_host::FileLocks::new(host.places.clone(), Arc::clone(&host.fs))
        .with_moments(Arc::clone(&host.seams.moments));
    let mut said = false;
    loop {
        if params.lives_on() && !host.fs.exists(&params.record).unwrap_or(true) {
            return Ok(None);
        }
        // `take` waits where another holds the lock: a runner that is to leave when its time is over looks first.
        let taken = if params.lives_on() && locks.is_held(&worker).unwrap_or(false) {
            Err(worker_ports::Taken::ByAnother {
                worker: worker.clone(),
            })
        } else {
            locks.take(&worker)
        };
        match taken {
            Ok(lock) => {
                held::record(&host.fs, host.places, &worker, &params.run)
                    .map_err(|e| failed("what the runner says of itself", e))?;
                return Ok(Some(lock));
            }
            Err(worker_ports::Taken::ByAnother { .. }) if params.lives_on() => {
                let serves = held::holder(&*host.fs, host.places, &worker).map(|h| h.run);
                if serves.as_deref() == Some(params.run.as_str()) {
                    return Ok(None);
                }
                if params.terminal && !said {
                    said = true;
                    crate::tell::tell!(
                        "the run before is being cleaned up: this start waits for it"
                    );
                }
                let (waiting, waited) = (locks.clone(), worker.clone());
                let free = tokio::task::spawn_blocking(move || waiting.wait_until_free(&waited));
                let over = time_is_over(&*host.seams.clock, params.until);
                tokio::select! {
                    freed = free => {
                        freed
                            .map_err(|e| failed("the wait for the lock", e))?
                            .map_err(|e| failed("the wait for the lock", e))?;
                    }
                    () = over => return Ok(None),
                }
            }
            Err(other) => return Err(boxed(other)),
        }
    }
}

/// How much later than its time a runner may wake and still find the time really over; later, nobody could hear while it passed (the
/// daemon was away, or the computer slept), and the whole time begins anew (SESSION-START-001). `[inferred]`, as the session's.
const LATE_BY: Duration = Duration::from_secs(10);
/// The time that begins anew when the length of the first is not known (it had passed when the runner began to wait). `[inferred]`:
/// the start's own, as the page gives it.
const TIME_ANEW: Duration = Duration::from_secs(120);

/// Returns when the start's time is over, at `until` (seconds of ctxloom's clock; none: never). A time that is found passed by more than
/// [`LATE_BY`] is not over: it begins anew, with the length it had, and is waited for again.
async fn time_is_over(clock: &dyn worker_ports::Clock, until: i64) {
    if until == 0 {
        return std::future::pending().await;
    }
    let seconds = |at: i64| {
        worker_ports::At::from_unix(Duration::from_secs(u64::try_from(at).unwrap_or_default()))
    };
    let mut end = seconds(until);
    let began = clock.now();
    let length = end
        .since_epoch()
        .checked_sub(began.since_epoch())
        .filter(|l| !l.is_zero())
        .unwrap_or(TIME_ANEW);
    loop {
        clock.sleep_until(end).await;
        let now = clock.now();
        let late = now.since_epoch().saturating_sub(end.since_epoch());
        if late <= LATE_BY {
            return;
        }
        end = now.checked_add(length).unwrap_or(end);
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
    super::host::ignore_the_file_size_signal();
    let fs = Arc::clone(&host.fs);
    let worker = params.worker();
    // Held until this function ends; the agent does not inherit it. The daemon notices a killed runner by it.
    let Some(_lock) = take_the_lock(&host, &params).await? else {
        // Another runner serves this very run, or this one's time is over, or its run is: it has nothing to do, and leaves.
        return Ok(nothing_to_do());
    };
    let asks = Arc::new(GrpcAsks::for_session(
        Arc::clone(&fs),
        params.record.clone(),
        params.session.clone(),
    ));
    let hold = Arc::new(OnceLock::new());
    // What the runner has to say of its own work goes into the run's log, and never to her terminal.
    let log = RunLog::of_run(&fs, host.places, &worker, &params.run);
    log.current();
    let _ends = super::record::CurrentLog;
    // A stop that cannot be recorded acts all the same: what it acts with is filled in once the agent's hold is made.
    let act = Cell::default();
    let acting = Arc::clone(&act);
    let opened = match open_store(
        &host,
        &params,
        &hold,
        Arc::new(move || {
            if let Some(driving) = acting.get() {
                driving.end(Ending::Stopped);
            }
        }),
        &log,
    )
    .await
    {
        Ok(opened) => Arc::new(opened),
        // A store that cannot be opened is no reason to say nothing: the end of the run is told, and that the store is damaged.
        Err(e) if params.child || params.settles => {
            // The file is what the person's command and the daemon move aside; the words of the error go beside it.
            let file = host
                .places
                .run_store(&worker, &params.run)
                .map(|file| file.display().to_string())
                .unwrap_or_default();
            tell_damaged(&host, &params, &log, &file, &e.to_string()).await;
            return Ok(nothing_to_do());
        }
        Err(e) => return Err(e),
    };

    // One way out for all: whatever happens between, the application is stopped in order (a runtime that goes while it runs can leave an
    // event undone as a dead letter, though its handler did not fail), the secret files are taken away, and only then is the error handed on.
    let boxed: crate::container::SharedSetup = Arc::new(OnceLock::new());
    let ran = between(
        &host,
        &params,
        &opened,
        (&hold, &act, &boxed),
        &asks,
        refused,
    )
    .await;
    opened.app.shutdown(SESSION_WITHIN).await;
    // What was made for an agent in a box goes with the request: its worktree stays only when something came of it, and is named.
    if let Some(start) = boxed.get() {
        for line in start.end() {
            crate::tell::tell!("{line}");
        }
    }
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
    (hold, act, in_box): (&Cell, &Cell, &crate::container::SharedSetup),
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
        !params.lives_on(),
        Arc::clone(&host.seams.clock),
    ));
    watch_the_terminal(&facts, params);
    let finished = earlier.iter().any(|e| matches!(e, RunEvent::RunEnded(_)));
    // A runner that is told to settle settles a run that never began too.
    let lost =
        !finished && (params.settles || earlier.iter().any(|e| matches!(e, RunEvent::RunBegun(_))));
    if before_the_start(host, params, &facts, &earlier, lost, &opened.log).await? {
        return Ok(nothing_to_do());
    }

    let Assembled {
        driving,
        door,
        guides,
        keeper,
        current,
        handover,
        mut clears,
    } = assemble(
        host,
        params,
        opened,
        &facts,
        asks,
        (hold, act, in_box),
        earlier.is_empty() && !params.settles,
    )
    .await?;
    let target = Arc::new(std::sync::Mutex::new(Target {
        app: Arc::clone(&opened.app),
        run: params.run.clone(),
        driving: Arc::clone(&driving),
    }));
    let signalled = Arc::new(std::sync::Mutex::new(None));
    let shared = Shared {
        current,
        handover,
        door: keeper,
        guides,
        target: Arc::clone(&target),
        signalled: Arc::clone(&signalled),
    };

    // Hang-up, Ctrl-C and a terminate are a stop: the request ends, and so does the agent with all it started.
    let (signals, heard) = match stop_on_signals(params.terminal, &target, &signalled) {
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
    let mut attached: Vec<tokio::task::JoinHandle<()>> = (!finished && !lost)
        .then(|| {
            tokio::spawn(stay_attached(
                Arc::clone(asks),
                Arc::clone(opened),
                params.run.clone(),
                over_rx.clone(),
            ))
        })
        .into_iter()
        .collect();

    // The runs of this process, the first to the last: a typed clear ends one and goes on in the next, and what the earlier ones have
    // yet to tell the daemon is told all the same.
    let mut lives: Vec<Life> = vec![Life {
        params: params.clone(),
        opened: Arc::clone(opened),
        facts: Arc::clone(&facts),
        driving: Arc::clone(&driving),
        asks: Arc::clone(asks),
        _lock: None,
    }];
    let waited = wait_through_clears(
        host,
        &shared,
        (&mut lives, &mut attached),
        (&over_rx, &mut clears),
        (refused, heard),
    )
    .await;
    conclude(
        params,
        &lives,
        waited,
        &signalled,
        (over_tx, signals, attached, door),
    )
    .await
}

/// Waits for the end of the last run of this process; a clear that she types on the way ends the run that is current and goes on in the
/// next, which the wait then follows. `None`: a signal was heard and the record did not take the stop in time.
async fn wait_through_clears(
    host: &Host<'_>,
    shared: &Shared,
    (lives, attached): (&mut Vec<Life>, &mut Vec<tokio::task::JoinHandle<()>>),
    (over_rx, clears): (
        &tokio::sync::watch::Receiver<bool>,
        &mut tokio::sync::mpsc::UnboundedReceiver<(
            worker_ports::ConversationId,
            worker_ports::Process,
        )>,
    ),
    (refused, heard): (
        BoxFuture<'_, StartRefused>,
        tokio::sync::watch::Receiver<u32>,
    ),
) -> Option<Waited> {
    let mut refused = Some(refused);
    until_over_or_given_up(
        async {
            loop {
                let now = lives.last().expect("a run");
                let (opened_now, run_now, facts_now) = (
                    Arc::clone(&now.opened),
                    now.params.run.clone(),
                    Arc::clone(&now.facts),
                );
                let refusal: BoxFuture<'_, StartRefused> = refused
                    .take()
                    .unwrap_or_else(|| Box::pin(std::future::pending()));
                tokio::select! {
                    done = until_over(&opened_now, &run_now, &facts_now, refusal) => return done,
                    Some(cleared) = clears.recv() => {
                        let next = {
                            let from = lives.last().expect("a run");
                            take_over(host, shared, from, cleared).await
                        };
                        let next = match next {
                            Ok(Some(next)) => next,
                            // A run that ended some other way first has no run that goes on: its own end is waited for.
                            Ok(None) => continue,
                            Err(e) => return Err(e),
                        };
                        attached.push(tokio::spawn(stay_attached(
                            Arc::clone(&next.asks),
                            Arc::clone(&next.opened),
                            next.params.run.clone(),
                            over_rx.clone(),
                        )));
                        lives.push(next);
                    }
                }
            }
        },
        heard,
        SIGNAL_RECORD_WITHIN,
    )
    .await
}

/// What the wait for the run's end comes to: the last run's events, and the refusal if the start was refused and no run began.
type Waited = Result<(Vec<RunEvent>, Option<StartRefused>), Failure>;

/// What `between` started and has to stop: the word that the run is over, the signals, the attachments, and the agent's door.
type Started = (
    tokio::sync::watch::Sender<bool>,
    tokio::task::JoinHandle<()>,
    Vec<tokio::task::JoinHandle<()>>,
    Arc<door_grpc::RunningDoor>,
);

/// What came of the request, once the wait is over: the last run's events, what the daemon took, and the end of everything that was started.
async fn conclude(
    params: &Params,
    lives: &[Life],
    waited: Option<Waited>,
    signalled: &Arc<std::sync::Mutex<Option<i32>>>,
    parts: Started,
) -> Result<Done, Failure> {
    let (opened, driving) = {
        let last = lives.last().expect("a run");
        (Arc::clone(&last.opened), Arc::clone(&last.driving))
    };
    let run = lives.last().expect("a run").params.run.clone();
    // A signal that was not answered by a record in time ended the wait: what is there is read as it stands, and the request says what
    // could not be recorded.
    let given_up = waited.is_none();
    let waited = match waited {
        Some(waited) => waited,
        None => Ok((opened.events(&run).await.unwrap_or_default(), None)),
    };

    let told = wind_up(params, lives, &waited, given_up, parts).await;
    // No command returns while the program that it holds is there: a run that is over, or a read that failed, leaves nothing running on a
    // person's machine. A program that is gone is not ended again. Not after a signal that the record did not take in time: the person
    // who pressed again is not made to wait, and the signal has told the agent to end already.
    if !given_up {
        driving.end_and_wait(Ending::Stopped).await;
    }
    let (events, start_refused) = waited?;
    let signalled = *signalled
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Ok(Done {
        events,
        refused: start_refused,
        signalled,
        told,
        trouble: given_up.then(|| "the end of the run was not on record in time".to_owned()),
    })
}

/// What the runs of this process have yet to tell the daemon is told, for a bound, and what was started is stopped: the runs' facts,
/// the signals, the attachments and the agent's door. Whether the daemon took it all.
async fn wind_up(
    params: &Params,
    lives: &[Life],
    waited: &Waited,
    given_up: bool,
    (over_tx, signals, attached, door): Started,
) -> bool {
    let told = match waited {
        _ if given_up => false,
        Ok((_, Some(_))) | Err(_) => true,
        Ok((_, None)) => {
            let all = futures::future::join_all(lives.iter().map(|l| l.opened.app.quiet()));
            tokio::time::timeout(params.tell_within, all).await.is_ok()
        }
    };
    let _ = over_tx.send(true);
    for life in lives {
        life.facts.close();
    }
    signals.abort();
    for attached in attached {
        attached.abort();
        let _ = attached.await;
    }
    if let Ok(door) = Arc::try_unwrap(door) {
        let _ = door.stop_within(Duration::from_secs(1)).await;
    }
    told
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
        // A run that ended as cleared and names the run that goes on is not the end of what this process serves.
        if events
            .iter()
            .any(|e| matches!(e, RunEvent::RunEnded(ended) if ended.goes_on_as.is_empty()))
        {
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
