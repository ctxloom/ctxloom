//! The interactive session's FRONTEND (U5: T9, S3, S17): what `ctxloom run`
//! does once the user's daemon has planned and prepared the session and
//! answered its one `Launch` (T10). The daemon decided everything about the
//! session; the frontend only puts the engine on the user's terminal, exactly
//! as the launch says, and tells the daemon what became of it:
//!
//! 1. it takes the session's lock (at once or refused, `sessions-session-
//!    running`, exit 48) and holds it for the TUI's whole life (rulings 85,
//!    92), so the session reads live;
//! 2. it starts the launch on the terminal (its program, arguments, WHOLE
//!    environment and directory, nothing inherited), unless the daemon says
//!    the run already ended (its launch given up): nothing would follow, feed
//!    or stop that engine, so none is started;
//! 3. it reports the start (`RecordRunnerStarted`, with the pid the spawn gave),
//!    waits for the TUI's exit, and reports it (`RecordRunExited`), or reports a
//!    launch that never started (`RecordLaunchFailed`);
//! 4. it lets the lock go, only after the exit was reported.
//!
//! Each report is a runs fact keyed by its run (`started:<run>`,
//! `exit:<run>`, `launch-failed:<run>`), so a report delivered twice, or one
//! the daemon also records, is a DUPLICATE. Each is ONE attempt (slice 4, a
//! daemon dying under a live TUI, owner 2026-11-14, replacing U5's 60 s
//! retry): the adapter behind [`Reports`] finds the daemon serving, or
//! starts one, and delivers it behind what the session's hold already holds,
//! or HOLDS it there (as a hook's facts are) when no up-to-date daemon takes
//! it; the frontend's next report, or any command's flush, delivers what is
//! held, in order. A report held or not delivered is said, and changes
//! nothing of the TUI.
//!
//! The run's LEASE (P5): the frontend takes it before its TUI starts
//! ([`Report::LeaseTaken`], replacing the daemon's launch-phase lease: the
//! last take holds), keeps it live while the TUI runs by the `WatchRun` stream
//! it holds open to the daemon, naming its holder (nothing renews), and lets
//! it go once its exit is reported. A frontend that dies, or is frozen, ends
//! its stream (HTTP/2 keepalive turns a silent peer into an ended one), and
//! the daemon's liveness watch ends the run once the lease's time has passed.
//!
//! The concurrency (the TUI waited for while the daemon's watch is read for
//! a stop) is the composition root's: this is the order of the steps, over
//! ports, so a test forces each race it is about.

use std::sync::Arc;

use library_application::Notice;
use run_ports::{
    BoxFuture, Delivery, Launch, LaunchFailure, Limits, Running, SessionHeld, SessionLock,
    TurnOutput,
};

use crate::error::RunControlError;
use crate::request::{Done, Ended};

/// What the frontend tells the daemon of its run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    /// The engine was spawned, with this pid.
    Started { pid: u32 },
    /// The engine exited: its code, or the signal that ended it.
    Exited {
        code: Option<i32>,
        signal: Option<i32>,
    },
    /// The engine was never started: `deterministic` says a retry would fail
    /// the same way.
    NotStarted { deterministic: bool, detail: String },
    /// The frontend takes the run's lease: it is the run's holder from
    /// here, in the daemon's stead, for `seconds` from its take.
    LeaseTaken { holder: String, seconds: u32 },
}

/// What the daemon prepared: the session's run, its resource names, and the
/// one launch the frontend starts.
#[derive(Clone, Debug)]
pub struct Prepared {
    /// The run's resource name (`projects/{project}/runs/{run}`).
    pub run: String,
    /// The session's resource name (`projects/{project}/sessions/{harp}`).
    pub session: String,
    pub launch: Launch,
}

/// What became of one report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reported {
    /// The daemon answered it, finally: applied, a duplicate, parked or
    /// refused.
    Delivered(Delivery),
    /// It is in the session's hold, for the next attempt (the frontend's
    /// next report, or any command's flush) to deliver in order: why.
    Held { why: String },
    /// It is neither recorded nor held (the hold could not keep it): why.
    Lost { why: String },
}

/// Where the frontend's reports go: ONE attempt at `report` for the run
/// `launch` starts, to the daemon serving now (found, or started when none
/// serves), behind what the session's hold holds; held when no up-to-date
/// daemon takes it.
pub trait Reports: Send + Sync {
    fn deliver<'a>(&'a self, launch: &'a Launch, report: &'a Report) -> BoxFuture<'a, Reported>;

    /// Whether the daemon serving says `prepared`'s run already ended. A
    /// daemon that is not there, or cannot tell, is no proof of an end: false.
    fn ended<'a>(&'a self, prepared: &'a Prepared) -> BoxFuture<'a, bool>;
}

/// The terminal the launch is started on: spawned (an `Err` started
/// nothing), then waited for to its exit. The root's is `run_terminal`'s,
/// its wait on a blocking thread; a stop it was made with asks the TUI to
/// stop, then kills it after the grace (s4-Q10).
pub trait Terminal: Send + Sync {
    fn start(&self, launch: &Launch, limits: &Limits) -> Result<Box<dyn Running>, LaunchFailure>;
    fn wait(&self, running: Box<dyn Running>) -> BoxFuture<'_, Result<TurnOutput, LaunchFailure>>;
}

/// What the frontend runs over.
pub struct Frontend<'a> {
    pub locks: &'a mut dyn SessionLock,
    pub terminal: &'a dyn Terminal,
    pub reports: &'a dyn Reports,
    pub limits: Limits,
    /// Who the frontend is as a lease holder (`frontend:<pid>`), and how
    /// long the lease it takes lasts, in seconds.
    pub holder: String,
    pub lease_seconds: u32,
    /// The engines a launch may name, asked what each can do
    /// ([`run_ports::Engine::resumes_interactive`]).
    pub engines: &'a [Arc<dyn run_ports::Engine>],
}

/// Why an engine whose run was already over is not started.
const ENDED_BEFORE_START: &str =
    "the daemon ended this session's run before its engine was started; run the command again";

/// What the TUI came to, before the daemon's last word: its end, and what the
/// frontend itself noticed (a report it could not deliver).
pub type Started = Done<Ended>;

impl Frontend<'_> {
    /// Run `prepared` on the terminal: the lock taken, the engine started and
    /// waited for, each step reported, the lock let go.
    pub async fn run(&mut self, prepared: &Prepared) -> Started {
        let mut notices = Vec::new();
        let result = self.session(prepared, &mut notices).await;
        Done { result, notices }
    }

    async fn session(
        &mut self,
        prepared: &Prepared,
        notices: &mut Vec<Notice>,
    ) -> Result<Ended, RunControlError> {
        let launch = &prepared.launch;
        let lock = match self.locks.hold(&launch.at.harp) {
            Ok(lock) => lock,
            Err(error) => {
                let report = Report::NotStarted {
                    deterministic: true,
                    detail: error.report().to_string(),
                };
                self.report(launch, &report, notices).await;
                return Err(RunControlError::Lock(error));
            }
        };
        // The frontend holds the run from here: the lease it takes replaces
        // the daemon's launch-phase one.
        let leased = Report::LeaseTaken {
            holder: self.holder.clone(),
            seconds: self.lease_seconds,
        };
        self.report(launch, &leased, notices).await;
        // Asked only now: an ended run records no lease, and nothing else
        // says so.
        if self.reports.ended(prepared).await {
            drop(lock);
            return Err(RunControlError::NotStarted {
                detail: ENDED_BEFORE_START.to_string(),
            });
        }
        let running = match self.terminal.start(launch, &self.limits) {
            Ok(running) => running,
            Err(failure) => return Err(self.not_started(launch, failure, lock, notices).await),
        };
        let started = Report::Started { pid: running.pid() };
        self.report(launch, &started, notices).await;
        let output = match self.terminal.wait(running).await {
            Ok(output) => output,
            Err(failure) => return Err(self.not_started(launch, failure, lock, notices).await),
        };
        let exited = Report::Exited {
            code: output.exit.code,
            signal: output.exit.signal,
        };
        self.report(launch, &exited, notices).await;
        // Let go only now: the session reads live until its exit is known.
        drop(lock);
        if resumable(self.engines, &launch.engine) {
            notices.push(Notice::SessionEnded {
                harp: launch.at.harp.clone(),
            });
        }
        Ok(Ended {
            harp: launch.at.harp.clone(),
            session: prepared.session.clone(),
            engine: launch.engine.clone(),
            code: output.exit.code,
        })
    }

    /// The launch that did not start (or whose wait broke): reported, the
    /// locks let go after.
    async fn not_started(
        &mut self,
        launch: &Launch,
        failure: LaunchFailure,
        lock: SessionHeld,
        notices: &mut Vec<Notice>,
    ) -> RunControlError {
        let report = Report::NotStarted {
            deterministic: failure.deterministic,
            detail: failure.detail.clone(),
        };
        self.report(launch, &report, notices).await;
        drop(lock);
        RunControlError::NotStarted {
            detail: failure.detail,
        }
    }

    /// One attempt at `report` (held when no up-to-date daemon takes it):
    /// whether the daemon recorded it (applied, or a duplicate). Anything
    /// else is said.
    async fn report(&self, launch: &Launch, report: &Report, notices: &mut Vec<Notice>) -> bool {
        match self.reports.deliver(launch, report).await {
            Reported::Delivered(Delivery::Applied | Delivery::Duplicate) => true,
            Reported::Delivered(delivery) => {
                notices.push(undelivered(report, &delivery));
                false
            }
            Reported::Held { why } => {
                notices.push(held(report, &why));
                false
            }
            Reported::Lost { why } => {
                notices.push(Notice::Finding {
                    text: format!(
                        "could not tell the daemon {}, nor hold it: {why}",
                        what(report)
                    ),
                    remedy: "the next daemon's start gives the session's run a grace, or ends it once its lease lapsed"
                        .to_string(),
                });
                false
            }
        }
    }
}

/// Whether an interactive session on `engine` binds a native session its
/// `run --session` can resume: the engine's own word
/// ([`run_ports::Engine::resumes_interactive`]). One that is not among
/// `engines` (a test engine) is told as resumable.
fn resumable(engines: &[Arc<dyn run_ports::Engine>], engine: &str) -> bool {
    engines
        .iter()
        .find(|known| known.name() == engine)
        .is_none_or(|known| known.resumes_interactive())
}

/// What a report tells, as a notice names it.
fn what(report: &Report) -> &'static str {
    match report {
        Report::Started { .. } => "the session's start",
        Report::Exited { .. } => "the session's exit",
        Report::NotStarted { .. } => "that the session never started",
        Report::LeaseTaken { .. } => "that it holds the session's run",
    }
}

/// What a report kept in the session's hold is said as (a DRAFT, the
/// owner's to word, as `hook-cli-held` is).
fn held(report: &Report, why: &str) -> Notice {
    Notice::Finding {
        text: format!("held {} for the next daemon: {why}", what(report)),
        remedy: "the next ctxloom command delivers it, in order".to_string(),
    }
}

/// What a report that did not reach the daemon is said as.
fn undelivered(report: &Report, delivery: &Delivery) -> Notice {
    let what = what(report);
    let why = match delivery {
        Delivery::Refused { detail } | Delivery::Unavailable { detail } => detail.clone(),
        Delivery::Unaccepted { refusal } => format!(
            "the daemon cannot take this client's offer ({})",
            refusal.type_url
        ),
        Delivery::TimedOut => "no daemon answered in time".to_string(),
        Delivery::NoSuchSession => "the daemon has no record of this session".to_string(),
        Delivery::Applied | Delivery::Duplicate => String::new(),
    };
    Notice::Finding {
        text: format!("could not tell the daemon {what}: {why}"),
        remedy: "the next daemon's start gives the session's run a grace, or ends it once its lease lapsed".to_string(),
    }
}

// ------------------------------------------------------ the run's feeds

/// One message the daemon feeds the run's client: the run-stream sequence of
/// the `TurnQueued` it belongs to (what the client's answer is keyed by), its
/// id, its text, and the delivery the daemon recorded it with (what the
/// engine's terminal places it by).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fed {
    pub sequence: u64,
    pub message_id: String,
    pub text: String,
    pub delivery: sessions::Delivery,
}

/// What the daemon says down the run's link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inbound {
    Feed(Fed),
    /// The run is to end: the TUI is asked to stop, as a `WatchRun` stop does.
    Stop,
}

/// How the client answers one feed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Taken {
    /// Posted to the engine now.
    Posted,
    /// At or below what the client already handled: nothing was posted.
    Already,
    /// The engine's socket would not take it.
    Refused { why: String },
}

/// The client's end of a run's link to its host side in the daemon.
pub trait RunLink: Send {
    /// The next thing the daemon says; none once the link is lost.
    fn next(&mut self) -> BoxFuture<'_, Option<Inbound>>;
    /// Answer `fed` (keyed by its sequence on the daemon's side).
    fn took<'a>(&'a self, fed: &'a Fed, taken: Taken) -> BoxFuture<'a, ()>;
}

/// The engine's way in: a turn started in the idle TUI, carrying the wake.
///
/// The post is a future, so a post that takes its time (an engine whose TUI
/// is reached over HTTP) never parks the task that also holds the run's
/// watch open (its lease) and hears its stop.
pub trait WakePoster: Send + Sync {
    fn post<'a>(&'a self, fed: &'a Fed) -> BoxFuture<'a, Result<(), String>>;
}

/// The last run-stream sequence the client handled, kept on disk beside the
/// session's fact hold so a re-attach resumes after it.
pub trait ResumeHold: Send + Sync {
    fn after(&self) -> u64;
    fn advance(&self, sequence: u64);
}

/// Why the feeds stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FeedsEnd {
    /// The daemon said stop.
    Stopped,
    /// The link ended without a stop: the caller re-attaches from the hold.
    LinkLost,
}

/// Post what the daemon feeds, until it says stop or the link is lost. The daemon decides what is
/// owed (its feed lists what the run's record says was not fed, a refused post included, whatever
/// the resume point), and the client follows: what it is offered is posted. The hold moves BEFORE
/// the post (rule 6: record, then hand): a crash between the two loses the feed to the TUI, and
/// never posts it twice, for the daemon lists nothing at or below the hold that was never refused.
pub async fn follow_feeds(
    link: &mut dyn RunLink,
    poster: &dyn WakePoster,
    hold: &dyn ResumeHold,
) -> FeedsEnd {
    while let Some(inbound) = link.next().await {
        let fed = match inbound {
            Inbound::Stop => return FeedsEnd::Stopped,
            Inbound::Feed(fed) => fed,
        };
        hold.advance(fed.sequence.max(hold.after()));
        let taken = match poster.post(&fed).await {
            Ok(()) => Taken::Posted,
            Err(why) => Taken::Refused { why },
        };
        link.took(&fed, taken).await;
    }
    FeedsEnd::LinkLost
}

#[cfg(test)]
#[path = "frontend.test.rs"]
mod tests;
