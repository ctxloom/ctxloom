//! The frontend's order of steps over scripted ports: the locks around the
//! TUI (the session's, and the run's own it took before it asked, U5's
//! start-report race), each report after the step it reports, one attempt
//! each, held when no daemon takes it (slice 4, a daemon dying under a live
//! TUI), each race forced by the script.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use run_ports::{
    BoxFuture, Delivery, Exit, Launch, LaunchFailure, LaunchKind, Limits, Running, Stdio,
    TurnCommand, TurnOutput,
};
use session_ports::{Held, LockError, SessionLock};

use super::{Frontend, Prepared, Report, Reported, Reports, Terminal};
use crate::RunControlError;

/// Everything that happened, in order.
type Timeline = Arc<Mutex<Vec<String>>>;

fn said(timeline: &Timeline, what: impl Into<String>) {
    timeline.lock().unwrap().push(what.into());
}

/// A lock that says when it is taken and let go, or is held by another.
struct Locks {
    timeline: Timeline,
    held_by_another: bool,
}

struct Guard(Timeline, String);

impl Drop for Guard {
    fn drop(&mut self) {
        said(&self.0, format!("unlock {}", self.1));
    }
}

impl SessionLock for Locks {
    fn hold(&mut self, harp: &str) -> Result<Held, LockError> {
        if self.held_by_another {
            return Err(LockError::Held(coded_diagnostic::Report::new(
                "file-lock-held",
            )));
        }
        said(&self.timeline, format!("lock {harp}"));
        Ok(Held::new(Guard(
            Arc::clone(&self.timeline),
            harp.to_string(),
        )))
    }
}

struct Spawned(u32);

impl Running for Spawned {
    fn pid(&self) -> u32 {
        self.0
    }

    fn finish(self: Box<Self>) -> Result<TurnOutput, LaunchFailure> {
        unreachable!("the frontend waits through its terminal")
    }
}

/// A terminal that spawns (or refuses to) and exits as told.
struct Tty {
    timeline: Timeline,
    refuse: bool,
    exit: Exit,
    /// What it was started with.
    started: Mutex<Option<Launch>>,
}

impl Terminal for Tty {
    fn start(&self, launch: &Launch, _: &Limits) -> Result<Box<dyn Running>, LaunchFailure> {
        if self.refuse {
            return Err(LaunchFailure {
                deterministic: true,
                detail: "no such program".to_string(),
            });
        }
        said(&self.timeline, "spawn");
        *self.started.lock().unwrap() = Some(launch.clone());
        Ok(Box::new(Spawned(4242)))
    }

    fn wait(&self, _: Box<dyn Running>) -> BoxFuture<'_, Result<TurnOutput, LaunchFailure>> {
        said(&self.timeline, "exited");
        let exit = self.exit;
        Box::pin(async move {
            Ok(TurnOutput {
                exit,
                stdout: Vec::new(),
                stderr: Vec::new(),
                timed_out: false,
                truncated: false,
                drain_incomplete: false,
            })
        })
    }
}

/// A daemon that answers each attempt as scripted (then applies).
struct Daemon {
    timeline: Timeline,
    script: Mutex<VecDeque<Reported>>,
    /// The lease reports it was told, in order, off the timeline: `taken`
    /// says where in it each came.
    leases: Mutex<Vec<String>>,
    /// Whether it says the run is already over.
    ended: bool,
}

impl Reports for Daemon {
    fn ended<'a>(&'a self, _: &'a Prepared) -> BoxFuture<'a, bool> {
        Box::pin(async { self.ended })
    }

    fn deliver<'a>(&'a self, _: &'a Launch, report: &'a Report) -> BoxFuture<'a, Reported> {
        let lease = match report {
            Report::LeaseTaken { holder, seconds } => Some(format!("taken {holder} {seconds}")),
            _ => None,
        };
        if let Some(lease) = lease {
            let at = self.timeline.lock().unwrap().len();
            self.leases.lock().unwrap().push(format!("{at}:{lease}"));
            return Box::pin(async { Reported::Delivered(Delivery::Applied) });
        }
        let reported = self
            .script
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(Reported::Delivered(Delivery::Applied));
        said(
            &self.timeline,
            format!("report {} {}", name(report), outcome(&reported)),
        );
        Box::pin(async move { reported })
    }
}

fn name(report: &Report) -> &'static str {
    match report {
        Report::Started { .. } => "started",
        Report::Exited { .. } => "exited",
        Report::NotStarted { .. } => "not-started",
        Report::LeaseTaken { .. } => "lease-taken",
    }
}

fn outcome(reported: &Reported) -> &'static str {
    match reported {
        Reported::Delivered(Delivery::Applied) => "applied",
        Reported::Delivered(Delivery::Duplicate) => "duplicate",
        Reported::Delivered(Delivery::Refused { .. } | Delivery::Unaccepted { .. }) => "refused",
        Reported::Delivered(Delivery::NoSuchSession) => "no-such-session",
        Reported::Delivered(Delivery::Unavailable { .. } | Delivery::TimedOut) => "unreached",
        Reported::Held { .. } => "held",
        Reported::Lost { .. } => "lost",
    }
}

fn held() -> Reported {
    Reported::Held {
        why: "no ctxloom daemon could be reached or started".to_string(),
    }
}

fn prepared() -> Prepared {
    let mut command = TurnCommand::new("/bin/claude");
    command.args = vec!["--settings".to_string(), "hooks.json".to_string()];
    command
        .env
        .insert("HOME".to_string(), "/s/home".to_string());
    command.cwd = Some("/work".to_string());
    let mut launch = Launch::new(LaunchKind::Terminal, "claude-code", Stdio::Inherit, command);
    launch.at.harp = "amber-quiet-heron".to_string();
    launch.at.run = "00000000-0000-0000-0000-000000000001".to_string();
    launch.at.incarnation = 1;
    Prepared {
        run: "projects/p/runs/00000000-0000-0000-0000-000000000001".to_string(),
        session: "projects/p/sessions/amber-quiet-heron".to_string(),
        launch,
    }
}

struct Rig {
    timeline: Timeline,
    locks: Locks,
    tty: Tty,
    daemon: Daemon,
    engines: Vec<Arc<dyn run_ports::Engine>>,
}

/// An engine of a made-up name, that does or does not resume its
/// interactive session: what it says, not what it is called, decides.
struct Stub {
    name: &'static str,
    resumes: bool,
}

impl run_ports::Engine for Stub {
    fn name(&self) -> &str {
        self.name
    }
    fn resumes_interactive(&self) -> bool {
        self.resumes
    }
    fn prepare(
        &self,
        _: &run_ports::PrepareRequest,
    ) -> Result<run_ports::Prepared, run_ports::EngineError> {
        unreachable!()
    }
    fn drive_turn(
        &self,
        _: &run_ports::TurnRequest,
    ) -> Result<TurnCommand, run_ports::EngineError> {
        unreachable!()
    }
    fn finish_turn(&self, _: &TurnOutput) -> run_ports::TurnOutcome {
        unreachable!()
    }
    fn drive_interactive(
        &self,
        _: &run_ports::TurnRequest,
    ) -> Result<TurnCommand, run_ports::EngineError> {
        unreachable!()
    }
}

fn rig(script: Vec<Reported>) -> Rig {
    let timeline = Timeline::default();
    Rig {
        locks: Locks {
            timeline: Arc::clone(&timeline),
            held_by_another: false,
        },
        tty: Tty {
            timeline: Arc::clone(&timeline),
            refuse: false,
            exit: Exit {
                code: Some(0),
                signal: None,
            },
            started: Mutex::new(None),
        },
        daemon: Daemon {
            timeline: Arc::clone(&timeline),
            script: Mutex::new(script.into()),
            leases: Mutex::new(Vec::new()),
            ended: false,
        },
        timeline,
        engines: vec![
            Arc::new(Stub {
                name: "resuming",
                resumes: true,
            }),
            Arc::new(Stub {
                name: "opencode",
                resumes: true,
            }),
            Arc::new(Stub {
                name: "binding-none",
                resumes: false,
            }),
        ],
    }
}

async fn run(rig: &mut Rig) -> super::Started {
    let mut frontend = Frontend {
        locks: &mut rig.locks,
        terminal: &rig.tty,
        reports: &rig.daemon,
        limits: Limits::new(Duration::from_secs(1)),
        holder: HOLDER.to_string(),
        lease_seconds: 60,
        engines: &rig.engines,
    };
    frontend.run(&prepared()).await
}

fn timeline(rig: &Rig) -> Vec<String> {
    rig.timeline.lock().unwrap().clone()
}

/// The session lock is held before the terminal starts, the start and exit are each reported
/// after their step, and the lock is released only once the exit is reported.
#[tokio::test]
async fn test_the_lock_is_taken_before_the_start_and_let_go_after_the_exit_is_reported() {
    let mut rig = rig(Vec::new());
    let done = run(&mut rig).await;
    let ended = done.result.as_ref().unwrap().clone();
    assert_eq!(ended.harp, "amber-quiet-heron");
    assert_eq!(ended.session, "projects/p/sessions/amber-quiet-heron");
    assert_eq!(ended.engine, "claude-code");
    assert_eq!(ended.code, Some(0));
    assert!(told(&done).is_empty());
    assert_eq!(
        timeline(&rig),
        [
            "lock amber-quiet-heron",
            "spawn",
            "report started applied",
            "exited",
            "report exited applied",
            "unlock amber-quiet-heron",
        ]
    );
}

/// A run its daemon already ended (a launch given up while its frontend was held) starts no
/// engine: it is refused as never started, saying why, and the lock is let go.
#[tokio::test]
async fn test_a_run_that_already_ended_starts_no_engine_and_says_why() {
    let mut rig = rig(Vec::new());
    rig.daemon.ended = true;
    let done = run(&mut rig).await;
    let Err(RunControlError::NotStarted { detail }) = &done.result else {
        panic!("refused: {:?}", done.result);
    };
    assert!(detail.contains("ended this session's run"), "{detail}");
    assert_eq!(
        timeline(&rig),
        ["lock amber-quiet-heron", "unlock amber-quiet-heron"],
        "no engine, and nothing reported on a run that is over"
    );
}

/// The terminal is started with the launch the daemon prepared, unchanged.
#[tokio::test]
async fn test_the_launch_is_started_exactly_as_the_daemon_said() {
    let mut rig = rig(Vec::new());
    let _ = run(&mut rig).await;
    let started = rig.tty.started.lock().unwrap().clone().unwrap();
    assert_eq!(started, prepared().launch);
}

/// A terminal ended by a signal reports no exit code.
#[tokio::test]
async fn test_a_signal_s_end_is_reported_as_the_signal() {
    let mut rig = rig(Vec::new());
    rig.tty.exit = Exit {
        code: None,
        signal: Some(15),
    };
    let done = run(&mut rig).await;
    assert_eq!(done.result.unwrap().code, None);
}

/// A session lock held by another process starts no terminal, ends the command with a lock
/// error and reports the launch as not started.
#[tokio::test]
async fn test_a_lock_another_holds_starts_nothing_and_reports_the_launch_failed() {
    let mut rig = rig(Vec::new());
    rig.locks.held_by_another = true;
    let done = run(&mut rig).await;
    assert!(matches!(
        done.result,
        Err(RunControlError::Lock(LockError::Held(_)))
    ));
    assert_eq!(timeline(&rig), ["report not-started applied"]);
}

/// A terminal that fails to start is reported as not started, ends the command with that
/// detail, and releases the session lock after the report.
#[tokio::test]
async fn test_a_launch_that_does_not_start_is_reported_and_its_lock_let_go() {
    let mut rig = rig(Vec::new());
    rig.tty.refuse = true;
    let done = run(&mut rig).await;
    assert!(
        matches!(&done.result, Err(RunControlError::NotStarted { detail }) if detail == "no such program")
    );
    assert_eq!(
        timeline(&rig),
        [
            "lock amber-quiet-heron",
            "report not-started applied",
            "unlock amber-quiet-heron",
        ]
    );
}

const HOLDER: &str = "frontend:4242";

/// The frontend takes the run's lease before its TUI starts; the exit it
/// reports is what lets the lease go (the run's own end), so it says no
/// release of its own.
#[tokio::test]
async fn test_the_lease_is_taken_before_the_tui_starts_and_its_exit_alone_ends_it() {
    let mut rig = rig(Vec::new());
    let done = run(&mut rig).await;
    assert!(done.result.is_ok());
    let line = timeline(&rig);
    let at = |what: &str| line.iter().position(|t| t == what).unwrap();
    let leases = rig.daemon.leases.lock().unwrap().clone();
    assert_eq!(leases, [format!("{}:taken frontend:4242 60", at("spawn"))]);
}

/// No daemon takes the start: it is HELD (one attempt, no retry), the run's
/// own lock kept, so a daemon started meanwhile reads the run's owner alive;
/// the exit's attempt delivers what is held first (the adapter's), and both
/// locks go once the exit is reported.
#[tokio::test]
async fn test_a_held_start_keeps_the_runs_lock_until_the_exit_is_reported() {
    let mut rig = rig(vec![held()]);
    let done = run(&mut rig).await;
    assert!(done.result.is_ok());
    assert_eq!(
        timeline(&rig),
        [
            "lock amber-quiet-heron",
            "spawn",
            "report started held",
            "exited",
            "report exited applied",
            "unlock amber-quiet-heron",
        ]
    );
    assert_eq!(told(&done).len(), 1, "{:?}", told(&done));
    let said = format!("{:?}", told(&done)[0]);
    assert!(said.contains("held the session's start"), "{said}");
}

/// A report is ONE attempt: one the daemon left unsettled is held by the
/// adapter, never retried here.
#[tokio::test]
async fn test_a_report_is_one_attempt() {
    let mut rig = rig(vec![Reported::Delivered(Delivery::Applied), held()]);
    let done = run(&mut rig).await;
    assert!(done.result.is_ok());
    assert_eq!(
        timeline(&rig)
            .iter()
            .filter(|t| t.starts_with("report exited"))
            .count(),
        1
    );
    let said = format!("{:?}", told(&done));
    assert!(said.contains("held the session's exit"), "{said}");
}

/// A report neither recorded nor held is said, and changes nothing of the
/// TUI.
#[tokio::test]
async fn test_a_report_neither_recorded_nor_held_is_said() {
    let mut rig = rig(vec![Reported::Lost {
        why: "the hold is full".to_string(),
    }]);
    let done = run(&mut rig).await;
    assert!(done.result.is_ok());
    let said = format!("{:?}", told(&done));
    assert!(said.contains("nor hold it: the hold is full"), "{said}");
}

/// A start report the daemon refuses is told to the user with the daemon's reason, and is
/// attempted only once.
#[tokio::test]
async fn test_a_refused_report_is_said_at_once_and_not_retried() {
    let mut rig = rig(vec![Reported::Delivered(Delivery::Refused {
        detail: "the run has ended".to_string(),
    })]);
    let done = run(&mut rig).await;
    assert!(done.result.is_ok());
    assert_eq!(told(&done).len(), 1);
    let said = format!("{:?}", told(&done)[0]);
    assert!(said.contains("the session's start"), "{said}");
    assert!(said.contains("the run has ended"), "{said}");
    assert_eq!(
        timeline(&rig)
            .iter()
            .filter(|t| t.starts_with("report started"))
            .count(),
        1
    );
}

/// s4-Q14, H3 follow-up: a report the daemon answers no such session is
/// final, and said as such.
#[test]
fn a_report_to_a_session_with_no_record_is_said_so() {
    let library_application::Notice::Finding { text, .. } =
        super::undelivered(&Report::Started { pid: 1 }, &Delivery::NoSuchSession)
    else {
        panic!("a finding");
    };
    assert_eq!(
        text,
        "could not tell the daemon the session's start: the daemon has no record of this session"
    );
}

/// What the frontend said of the reports, the resume hint apart.
fn told(started: &super::Started) -> Vec<&library_application::Notice> {
    started
        .notices
        .iter()
        .filter(|n| !matches!(n, library_application::Notice::SessionEnded { .. }))
        .collect()
}

fn ended_notices(started: &super::Started) -> Vec<String> {
    started
        .notices
        .iter()
        .filter(|n| matches!(n, library_application::Notice::SessionEnded { .. }))
        .map(|n| match n {
            library_application::Notice::SessionEnded { harp } => harp.clone(),
            _ => unreachable!(),
        })
        .collect()
}

/// After the exit is reported, the user is told once how to resume the ended session.
#[tokio::test]
async fn test_an_ended_session_is_told_how_to_resume_once_after_the_exit_is_reported() {
    let mut rig = rig(Vec::new());
    let started = run(&mut rig).await;
    assert_eq!(
        ended_notices(&started),
        vec!["amber-quiet-heron".to_string()]
    );
}

/// A launch that never started gives no resume hint, since there is no session to resume.
#[tokio::test]
async fn test_a_launch_that_never_started_is_not_told_to_resume() {
    let mut rig = rig(Vec::new());
    rig.tty.refuse = true;
    let started = run(&mut rig).await;
    assert!(ended_notices(&started).is_empty());
}

/// An engine that cannot resume an interactive session gives no resume hint.
#[tokio::test]
async fn test_an_engine_that_binds_no_native_session_is_not_told_to_resume() {
    let mut rig = rig(Vec::new());
    let mut prepared = prepared();
    prepared.launch.engine = "binding-none".to_string();
    let mut frontend = Frontend {
        locks: &mut rig.locks,
        terminal: &rig.tty,
        reports: &rig.daemon,
        limits: Limits::new(Duration::from_secs(1)),
        holder: HOLDER.to_string(),
        lease_seconds: 60,
        engines: &rig.engines,
    };
    let started = frontend.run(&prepared).await;
    assert!(ended_notices(&started).is_empty());
}

/// The engine's own word decides, never its name: one called "opencode" that
/// resumes is told to be resumable.
#[tokio::test]
async fn test_an_engine_that_resumes_is_told_so_whatever_it_is_called() {
    let mut rig = rig(Vec::new());
    let mut prepared = prepared();
    prepared.launch.engine = "opencode".to_string();
    let mut frontend = Frontend {
        locks: &mut rig.locks,
        terminal: &rig.tty,
        reports: &rig.daemon,
        limits: Limits::new(Duration::from_secs(1)),
        holder: HOLDER.to_string(),
        lease_seconds: 60,
        engines: &rig.engines,
    };
    let started = frontend.run(&prepared).await;
    assert_eq!(
        ended_notices(&started),
        vec!["amber-quiet-heron".to_string()]
    );
}

/// An engine the composition does not know as a real one (a test engine) is
/// told as before: resumable.
#[tokio::test]
async fn test_an_engine_no_one_declares_is_told_to_resume() {
    let mut rig = rig(Vec::new());
    let mut prepared = prepared();
    prepared.launch.engine = "undeclared".to_string();
    let mut frontend = Frontend {
        locks: &mut rig.locks,
        terminal: &rig.tty,
        reports: &rig.daemon,
        limits: Limits::new(Duration::from_secs(1)),
        holder: HOLDER.to_string(),
        lease_seconds: 60,
        engines: &rig.engines,
    };
    let started = frontend.run(&prepared).await;
    assert_eq!(
        ended_notices(&started),
        vec!["amber-quiet-heron".to_string()]
    );
}

// ------------------------------------------------------ the run's feeds

use super::{follow_feeds, Fed, FeedsEnd, Inbound, ResumeHold, RunLink, Taken, WakePoster};

fn fed(sequence: u64, id: &str) -> Fed {
    Fed {
        sequence,
        message_id: id.to_string(),
        text: format!("text of {id}"),
        delivery: sessions::Delivery::Wake,
    }
}

/// A link that says what it is scripted to, then ends, and records what it was answered.
struct FakeLink {
    inbound: VecDeque<Inbound>,
    answered: Arc<Mutex<Vec<(u64, Taken)>>>,
}

impl RunLink for FakeLink {
    fn next(&mut self) -> BoxFuture<'_, Option<Inbound>> {
        let next = self.inbound.pop_front();
        Box::pin(async move { next })
    }

    fn took<'a>(&'a self, fed: &'a Fed, taken: Taken) -> BoxFuture<'a, ()> {
        self.answered.lock().unwrap().push((fed.sequence, taken));
        Box::pin(async {})
    }
}

/// A poster that records each message it posts, or refuses every one.
#[derive(Default)]
struct FakePoster {
    posted: Mutex<Vec<String>>,
    refuse: bool,
    /// A hold it reads the moment it is asked to post, as a crash at that
    /// moment would find it, and what it read.
    watching: Option<Arc<FakeHold>>,
    seen: Mutex<Vec<u64>>,
    /// The messages it refuses once, then takes.
    refuse_once: Mutex<Vec<String>>,
}

impl WakePoster for FakePoster {
    fn post<'a>(&'a self, fed: &'a Fed) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            if let Some(hold) = &self.watching {
                self.seen.lock().unwrap().push(hold.after());
            }
            let mut once = self.refuse_once.lock().unwrap();
            if let Some(at) = once.iter().position(|id| *id == fed.message_id) {
                once.remove(at);
                return Err("socket gone".to_string());
            }
            if self.refuse {
                return Err("socket gone".to_string());
            }
            self.posted.lock().unwrap().push(fed.message_id.clone());
            Ok(())
        })
    }
}

/// A poster whose post waits to be told it may finish.
struct SlowPoster(tokio::sync::Notify);

impl WakePoster for SlowPoster {
    fn post<'a>(&'a self, _: &'a Fed) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.0.notified().await;
            Ok(())
        })
    }
}

/// A post that is waiting does not park the task: what runs beside it (a lease's renewal) goes on
/// while it waits, on one thread.
#[tokio::test(flavor = "current_thread")]
async fn test_a_slow_post_does_not_hold_what_runs_beside_it() {
    let (mut link, _answered) = link(vec![Inbound::Feed(fed(5, "m-1"))]);
    let (poster, hold) = (
        SlowPoster(tokio::sync::Notify::new()),
        FakeHold(Mutex::new(0)),
    );
    let ticks = std::sync::atomic::AtomicU32::new(0);
    let renewing = async {
        for _ in 0..3 {
            tokio::task::yield_now().await;
            ticks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
        poster.0.notify_one();
    };
    let (end, ()) = tokio::join!(follow_feeds(&mut link, &poster, &hold), renewing);
    assert_eq!(end, FeedsEnd::LinkLost);
    assert_eq!(
        ticks.load(std::sync::atomic::Ordering::SeqCst),
        3,
        "the renewal ran during the post"
    );
}

/// A hold of the last sequence handled, in memory.
struct FakeHold(Mutex<u64>);

impl ResumeHold for FakeHold {
    fn after(&self) -> u64 {
        *self.0.lock().unwrap()
    }

    fn advance(&self, sequence: u64) {
        *self.0.lock().unwrap() = sequence;
    }
}

type Answers = Arc<Mutex<Vec<(u64, Taken)>>>;

fn link(inbound: Vec<Inbound>) -> (FakeLink, Answers) {
    let answered = Answers::default();
    let link = FakeLink {
        inbound: inbound.into(),
        answered: Arc::clone(&answered),
    };
    (link, answered)
}

/// A fed message is posted once and answered as taken, and the hold moves to its sequence.
#[tokio::test]
async fn test_a_feed_is_posted_once_and_answered_took() {
    let (mut link, answered) = link(vec![Inbound::Feed(fed(5, "m-1"))]);
    let (poster, hold) = (FakePoster::default(), FakeHold(Mutex::new(0)));
    let end = follow_feeds(&mut link, &poster, &hold).await;
    assert_eq!(end, FeedsEnd::LinkLost);
    assert_eq!(*poster.posted.lock().unwrap(), vec!["m-1".to_string()]);
    assert_eq!(*answered.lock().unwrap(), vec![(5, Taken::Posted)]);
    assert_eq!(hold.after(), 5);
}

/// The daemon decides what is owed: a feed it offers at or below the hold (a post the engine refused,
/// owed again) is posted, and the hold stays where it was.
#[tokio::test]
async fn test_a_feed_the_daemon_offers_at_or_below_the_hold_is_posted() {
    let (mut link, answered) = link(vec![
        Inbound::Feed(fed(4, "m-owed")),
        Inbound::Feed(fed(6, "m-new")),
    ]);
    let (poster, hold) = (FakePoster::default(), FakeHold(Mutex::new(5)));
    follow_feeds(&mut link, &poster, &hold).await;
    assert_eq!(
        *poster.posted.lock().unwrap(),
        vec!["m-owed".to_string(), "m-new".to_string()]
    );
    assert_eq!(
        *answered.lock().unwrap(),
        vec![(4, Taken::Posted), (6, Taken::Posted)]
    );
    assert_eq!(hold.after(), 6);
}

/// A stop ends the loop at once: nothing behind it is posted.
#[tokio::test]
async fn test_a_stop_ends_the_feeds_before_what_follows_it() {
    let (mut link, answered) = link(vec![
        Inbound::Feed(fed(1, "m-1")),
        Inbound::Stop,
        Inbound::Feed(fed(2, "m-2")),
    ]);
    let (poster, hold) = (FakePoster::default(), FakeHold(Mutex::new(0)));
    let end = follow_feeds(&mut link, &poster, &hold).await;
    assert_eq!(end, FeedsEnd::Stopped);
    assert_eq!(*poster.posted.lock().unwrap(), vec!["m-1".to_string()]);
    assert_eq!(answered.lock().unwrap().len(), 1);
}

/// A post the socket refuses is answered as refused, and the daemon sends it again (the hold moved before the post).
#[tokio::test]
async fn test_a_refused_post_is_answered_refused_and_not_held() {
    let (mut link, answered) = link(vec![Inbound::Feed(fed(3, "m-1"))]);
    let poster = FakePoster {
        refuse: true,
        ..FakePoster::default()
    };
    let hold = FakeHold(Mutex::new(2));
    follow_feeds(&mut link, &poster, &hold).await;
    assert_eq!(
        *answered.lock().unwrap(),
        vec![(
            3,
            Taken::Refused {
                why: "socket gone".to_string()
            }
        )]
    );
    assert_eq!(hold.after(), 3);
}

/// Rule 6, at most once: the hold moves BEFORE the post, so a crash between the
/// two finds the feed handled and posts it no more (it is lost to the TUI,
/// never posted twice).
#[tokio::test]
async fn test_the_hold_moves_before_the_post() {
    let (mut link, _) = link(vec![Inbound::Feed(fed(5, "m-1"))]);
    let hold = Arc::new(FakeHold(Mutex::new(0)));
    let poster = FakePoster {
        watching: Some(Arc::clone(&hold)),
        ..FakePoster::default()
    };
    follow_feeds(&mut link, &poster, hold.as_ref()).await;
    assert_eq!(*poster.seen.lock().unwrap(), vec![5]);
}

/// A post the socket refused is posted when the daemon sends it again, though
/// the hold moved past it before the post.
#[tokio::test]
async fn test_a_refused_post_is_posted_when_sent_again() {
    let (mut link, answered) = link(vec![
        Inbound::Feed(fed(3, "m-1")),
        Inbound::Feed(fed(3, "m-1")),
    ]);
    let poster = FakePoster {
        refuse_once: Mutex::new(vec!["m-1".to_string()]),
        ..FakePoster::default()
    };
    let hold = FakeHold(Mutex::new(2));
    follow_feeds(&mut link, &poster, &hold).await;
    assert_eq!(*poster.posted.lock().unwrap(), vec!["m-1".to_string()]);
    assert_eq!(
        *answered.lock().unwrap(),
        vec![
            (
                3,
                Taken::Refused {
                    why: "socket gone".to_string()
                }
            ),
            (3, Taken::Posted)
        ]
    );
}
