//! The TERMINAL runs the daemon prepares (U5: T9, S3, S17, S20). An
//! interactive session is planned, enqueued, named, minted and set up by the
//! daemon exactly as a session the command ran itself was (the run use
//! case's `Runs::interactive`, over the daemon's one store, in the
//! environment its client sent, S7), with ONE difference: its engine is not
//! started here. Its one `Launch` (T10) is handed to the client that asked,
//! the FRONTEND, which takes the session's lock, starts it on the user's
//! terminal and reports its start and its exit as the run's facts.
//!
//! [`Frontended`] is that difference: the runner launcher the daemon's
//! `Runs::interactive` drives. Its start records the launch on the run's
//! stream ([`PreparedLaunches`]) and says it is ready ([`Told::prepared`]) and waits for the frontend's start report; its wait
//! waits for the exit report. So everything the launcher and the run use
//! case do around a terminal session (the `RecordRunnerStarted` and `RecordRunExited`
//! it records, which the frontend's reports already made and are
//! DUPLICATES, the checkout released WIP-safe, the incarnation ended) is
//! done here, unchanged, once the frontend says the TUI exited.
//!
//! While it waits it watches for what the frontend must be told: the
//! session closed (S20) puts a `stop` on the run's watch, and the frontend
//! asks its TUI to stop, then kills it after the grace. A frontend that died
//! without reporting (its session's lock free and no exit recorded) ends
//! the wait as a kill.
//!
//! [`Terminals`] holds them, for the API: [`Terminals::create`] answers once
//! the launch is ready (or the run ended before that), and
//! [`Terminals::watch`] streams what came after: a stop, what the run
//! noticed, its end.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::reports::{after_exit, events_of, RunRecord};
use daemon_proto::v1;
use run_application::Done;
use run_ports::{
    Exit, Launch, LaunchAt, LaunchFailure, LaunchKind, Limits, ProgramNotFound, RunnerLauncher,
    Running, TurnCommand, TurnOutput,
};

/// How long a prepared session waits for its frontend's start report before
/// its launch is given up as never started.
pub const START_WITHIN: Duration = Duration::from_secs(300);

/// The longest a watch of a run's stream waits between two looks at its
/// head, for a commit the store's signal does not carry. A prepared
/// session's waits ([`Frontended`]) have no such bound: every fact they wait
/// for commits through the daemon's store, whose signal wakes them.
pub const RECHECK: Duration = Duration::from_secs(5);

/// A session to prepare: what a hosted one-shot is asked (its project,
/// where and in what its client runs, S7, and what it asks), the run
/// interactive.
pub type TerminalRequest = crate::HostRequest;

/// What prepares a session: the root's, which runs it on a thread of its
/// own over the daemon's store with a [`Frontended`] launcher telling
/// `told`, and tells `told` its end.
pub trait TerminalHost: Send + Sync {
    fn host(&self, request: TerminalRequest, told: Told) -> Option<JoinHandle<()>>;

    /// The launch recorded on `run`'s stream for its frontend (its secrets
    /// opened here); none when the stream holds none.
    fn launch_of(&self, run: &str) -> Option<Launch>;
}

/// Where a prepared session's launch is recorded, for its frontend to read
/// (owner 2026-11-28: the launch is a record, never a hand-off in memory):
/// the run's stream, its secrets sealed to the project's key.
pub trait PreparedLaunches: Send + Sync {
    fn record(&self, launch: &Launch) -> Result<(), LaunchFailure>;
}

/// What the frontend's reports came to, as the run's and the session's
/// streams hold them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    /// The engine was spawned, with this pid.
    pub started: Option<u32>,
    /// It exited.
    pub exited: Option<Exit>,
    /// It never started.
    pub failed: Option<LaunchFailure>,
    /// The session was closed (S20).
    pub closed: bool,
}

/// Where a prepared session's reports are read: its run's stream and its
/// session's, at `at`. The root reads the daemon's store.
pub trait FrontendReports: Send + Sync {
    fn seen(&self, at: &LaunchAt) -> Seen;
}

/// The time a waiting session waits in: a wait for the store's next commit,
/// and how long since it began. Every fact a prepared session waits for (the
/// frontend's reports, the session's close, the run's end) commits through
/// the daemon's store, whose signal ends the wait; nothing else does. The
/// root's is the clock and that signal; a test's is a counter.
pub trait Waits: Send + Sync {
    fn elapsed(&self) -> Duration;

    /// Starts watching for a commit. Called before the reads a wait follows,
    /// so a commit that lands between those reads and the wait ends it at
    /// once instead of being missed.
    fn arm(&self);

    /// Waits until a commit lands after the last [`Waits::arm`]; with a
    /// `deadline`, until it has passed if none does first (one timed wait to
    /// the deadline, never periodic wakes). Without one, a commit alone ends
    /// it.
    fn wait(&self, deadline: Option<Duration>);
}

/// A session's run as the API names it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placed {
    /// The run's id (text).
    pub run: String,
    /// The session's resource name (`projects/{project}/sessions/{harp}`).
    pub name: String,
    pub engine: String,
    /// What the session said before its terminal starts (its plan's, its
    /// sign-in's, what its launch left out): its frontend says them once the
    /// terminal is over. The frontend's exit is the run's end, which this
    /// daemon cannot add to.
    pub notices: Vec<v1::Notice>,
}

/// What a `create` waits for.
enum Heard {
    Prepared(Placed),
    Ended(Vec<v1::RunEvent>),
}

/// What a prepared session tells the daemon of itself.
#[derive(Clone)]
pub struct Told {
    /// The creating call's own reply (a rendezvous within one call, not a
    /// hand-off between components); the creator is unparked when it is
    /// filled.
    reply: Arc<Mutex<Option<Heard>>>,
    creator: std::thread::Thread,
    prepared: Arc<Mutex<Option<Placed>>>,
    /// What its plan said by the time it was placed.
    noticed: Arc<Mutex<Option<Vec<v1::Notice>>>>,
    /// Its frontend was told to stop.
    stopped: Arc<std::sync::atomic::AtomicBool>,
    record: Arc<dyn RunRecord>,
}

impl Told {
    fn answer(&self, heard: Heard) {
        *self.reply.lock().unwrap_or_else(PoisonError::into_inner) = Some(heard);
        self.creator.unpark();
    }

    /// What it has said by the time its run is placed.
    pub fn noticed(&self, notices: Vec<v1::Notice>) {
        *self.noticed.lock().unwrap_or_else(PoisonError::into_inner) = Some(notices);
    }

    /// Its launch is recorded, ready for its frontend.
    pub fn prepared(&self, mut placed: Placed) {
        let mut said = self
            .noticed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .unwrap_or_default();
        said.append(&mut placed.notices);
        placed.notices = said;
        *self.prepared.lock().unwrap_or_else(PoisonError::into_inner) = Some(placed.clone());
        self.answer(Heard::Prepared(placed));
    }

    /// Its frontend is to stop its TUI, for `reason`, once: recorded as the
    /// run's stop, which its watch tails.
    pub fn stop(&self, reason: &str) {
        let placed = self
            .prepared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let Some(placed) = placed else { return };
        if !self.stopped.swap(true, std::sync::atomic::Ordering::SeqCst) {
            self.record.stop(&placed.run, reason);
        }
    }

    /// It is over. A session whose launch was ready ended on its own stream
    /// (its frontend's exit report is its `RunEnded`, which its watch tails);
    /// one that was not is told to the call that asked for it: what it
    /// noticed, then its end.
    pub fn done<T>(&self, done: &Done<T>) {
        let placed = self
            .prepared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        match placed {
            Some(placed) => self.record.noticed(&placed.run, &after_exit(&done.notices)),
            None => self.answer(Heard::Ended(events_of(done, None))),
        }
    }
}

/// What a `create` came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Created {
    /// Ready: the launch for its frontend, watched by its run, and the
    /// bearer it attaches to the runner service with, when the daemon mints
    /// one.
    Prepared(Placed, Box<Launch>, Option<String>),
    /// Over before its launch was ready: what it noticed, then its end.
    Ended(Vec<v1::RunEvent>),
}

/// What mints and records a terminal run's bootstrap token (the daemon's
/// `record_bootstrap`, its digest on the run's stream first), run to
/// completion for a caller on a blocking thread.
pub trait RunCredentials: Send + Sync {
    fn bootstrap(&self, run: &str) -> Result<run_ports::Token, String>;
}

/// A run that ended before it started, for `detail`.
fn not_started(detail: &str) -> Created {
    Created::Ended(vec![v1::RunEvent {
        event: Some(v1::run_event::Event::End(run_control::client::end_of(
            &run_application::RunError::NotStarted {
                detail: detail.to_string(),
            },
        ))),
        ..Default::default()
    }])
}

/// The sessions the daemon prepares: the threads that run them, which it
/// counts; everything else about a run is its stream's.
pub struct Terminals {
    host: Box<dyn TerminalHost>,
    record: Arc<dyn RunRecord>,
    /// What mints a run's bootstrap token for its frontend; none, no
    /// runner service is served and the frontend is given none.
    credentials: Option<Arc<dyn RunCredentials>>,
    /// The hosting threads, the runner's own: counted for the daemon's
    /// idleness.
    threads: Mutex<Vec<JoinHandle<()>>>,
}

impl Terminals {
    pub fn new(host: Box<dyn TerminalHost>, record: Arc<dyn RunRecord>) -> Terminals {
        Terminals {
            host,
            record,
            credentials: None,
            threads: Mutex::new(Vec::new()),
        }
    }

    /// Give each run's frontend a bootstrap token, minted by `credentials`.
    pub fn with_credentials(mut self, credentials: Arc<dyn RunCredentials>) -> Terminals {
        self.credentials = Some(credentials);
        self
    }

    fn threads(&self) -> MutexGuard<'_, Vec<JoinHandle<()>>> {
        self.threads.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Prepare `request`, and answer once its launch is ready or it ended.
    /// Blocks until then (the API's edge runs it on a blocking thread).
    pub fn create(&self, request: TerminalRequest) -> Created {
        let reply: Arc<Mutex<Option<Heard>>> = Arc::default();
        let told = Told {
            reply: Arc::clone(&reply),
            creator: std::thread::current(),
            prepared: Arc::default(),
            noticed: Arc::default(),
            stopped: Arc::default(),
            record: Arc::clone(&self.record),
        };
        if let Some(thread) = self.host.host(request, told) {
            let mut threads = self.threads();
            threads.retain(|thread| !thread.is_finished());
            threads.push(thread);
        }
        let heard = loop {
            let heard = reply.lock().unwrap_or_else(PoisonError::into_inner).take();
            match heard {
                Some(heard) => break heard,
                None => std::thread::park(),
            }
        };
        match heard {
            Heard::Prepared(placed) => {
                let launch = self.host.launch_of(&placed.run);
                let credential = self.credential_of(&placed.run);
                match (launch, credential) {
                    (Some(launch), Ok(credential)) => {
                        Created::Prepared(placed, Box::new(launch), credential)
                    }
                    (None, _) => not_started("the session's launch was not on its run's stream"),
                    (_, Err(detail)) => not_started(&detail),
                }
            }
            Heard::Ended(events) => Created::Ended(events),
        }
    }

    /// The bearer `run`'s frontend attaches with: its bootstrap token,
    /// minted and recorded ([`RunCredentials`]), composed with the run.
    fn credential_of(&self, run: &str) -> Result<Option<String>, String> {
        let Some(credentials) = &self.credentials else {
            return Ok(None);
        };
        let token = credentials.bootstrap(run)?;
        Ok(Some(
            run_ports::Bearer::compose(run, &token).expose().to_string(),
        ))
    }

    /// How many it prepares or holds open now: threads running a session
    /// (each is a client the daemon serves, for its idleness).
    pub fn hosting(&self) -> usize {
        self.threads()
            .iter()
            .filter(|thread| !thread.is_finished())
            .count()
    }
}

/// The runner launcher of a session the daemon prepares: its terminal launch
/// handed to the frontend, its start and exit the frontend's reports. Every
/// other launch is not this launcher's (refused, nothing started); a
/// program is found as `finder` finds it.
pub struct Frontended {
    pub told: Told,
    /// The harp of the project the session is in, which its resource name
    /// is rooted on.
    pub project_harp: String,
    pub reports: Arc<dyn FrontendReports>,
    /// Where its launch is recorded for the frontend.
    pub launches: Arc<dyn PreparedLaunches>,
    pub waits: Arc<dyn Waits>,
    /// The path of the lock of the session of a harp, which its frontend
    /// takes.
    pub lock_path: Arc<dyn Fn(&str) -> String + Send + Sync>,
    pub finder: Arc<dyn RunnerLauncher>,
}

fn not_this(what: &str) -> LaunchFailure {
    LaunchFailure {
        deterministic: true,
        detail: format!("a session the daemon prepares starts no {what}"),
    }
}

impl RunnerLauncher for Frontended {
    fn launch_piped(&self, _: &TurnCommand) -> Result<run_ports::PipedProcess, LaunchFailure> {
        Err(not_this("piped process"))
    }

    fn launch(&self, _: &TurnCommand, _: &Limits) -> Result<Box<dyn Running>, LaunchFailure> {
        Err(not_this("turn"))
    }

    fn launch_terminal(&self, _: &TurnCommand) -> Result<Box<dyn Running>, LaunchFailure> {
        Err(not_this("terminal of its own"))
    }

    fn find_program(&self, command: &TurnCommand) -> Result<String, ProgramNotFound> {
        self.finder.find_program(command)
    }

    /// Hand the terminal launch to its frontend, and wait for its start
    /// report (at most [`START_WITHIN`]): its pid, or why it never started.
    fn start(&self, launch: &Launch, _: &Limits) -> Result<Box<dyn Running>, LaunchFailure> {
        if launch.kind != LaunchKind::Terminal {
            return Err(not_this("child or turn"));
        }
        let mut launch = launch.clone();
        launch.session_lock = (self.lock_path)(&launch.at.harp);
        // Its record is sealed to its project's key: the launch names the
        // project (its harp) when the plan left it empty.
        if launch.at.project_id.is_empty() {
            launch.at.project_id.clone_from(&self.project_harp);
        }
        let name = sessions::SessionName::new(&self.project_harp, &launch.at.harp)
            .map(|name| name.to_string())
            .unwrap_or_default();
        let placed = Placed {
            run: launch.at.run.clone(),
            name,
            engine: launch.engine.clone(),
            notices: run_application::launch_notices(&launch.ignored, &launch.left_out)
                .iter()
                .map(run_control::client::notice_of)
                .collect(),
        };
        let at = launch.at.clone();
        self.launches.record(&launch)?;
        self.told.prepared(placed);
        let since = self.waits.elapsed();
        loop {
            self.waits.arm();
            let seen = self.reports.seen(&at);
            if let Some(failed) = seen.failed {
                return Err(failed);
            }
            if let Some(pid) = seen.started {
                return Ok(Box::new(Frontend {
                    at,
                    pid,
                    told: self.told.clone(),
                    reports: Arc::clone(&self.reports),
                    waits: Arc::clone(&self.waits),
                }));
            }
            let waited = self.waits.elapsed().saturating_sub(since);
            if waited >= START_WITHIN {
                return Err(LaunchFailure {
                    deterministic: false,
                    detail: format!(
                        "no frontend started the session within {}",
                        duration_text::format_exact(START_WITHIN)
                    ),
                });
            }
            self.waits.wait(Some(START_WITHIN - waited));
        }
    }
}

/// A session its frontend started: waited for until its exit is reported.
struct Frontend {
    at: LaunchAt,
    pid: u32,
    told: Told,
    reports: Arc<dyn FrontendReports>,
    waits: Arc<dyn Waits>,
}

fn output(exit: Exit) -> TurnOutput {
    TurnOutput {
        exit,
        stdout: Vec::new(),
        stderr: Vec::new(),
        timed_out: false,
        truncated: false,
        drain_incomplete: false,
    }
}

impl Running for Frontend {
    fn pid(&self) -> u32 {
        self.pid
    }

    /// The exit its frontend reports; the session's close told to the
    /// frontend as a stop on the way. A frontend gone without reporting stops
    /// renewing its run's lease, and the scheduler's alarm ends the run:
    /// that end is read here as the run's exit.
    fn finish(self: Box<Self>) -> Result<TurnOutput, LaunchFailure> {
        loop {
            self.waits.arm();
            let seen = self.reports.seen(&self.at);
            if let Some(exit) = seen.exited {
                return Ok(output(exit));
            }
            // A report that cannot be read is no report: the session is not
            // left waiting on a stream it cannot see.
            if let Some(failed) = seen.failed {
                return Err(failed);
            }
            if seen.closed {
                self.told.stop("closed");
            }
            // Every fact that ends this wait (the exit, the close, the run's
            // end by the lease alarm) commits through the daemon's store: its
            // signal alone wakes it.
            self.waits.wait(None);
        }
    }
}

#[cfg(test)]
#[path = "terminal.test.rs"]
mod tests;
