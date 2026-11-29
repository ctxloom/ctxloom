//! A session the daemon prepares: its launch handed over and answered, its
//! start and exit the frontend's reports, its close told as a stop, and a
//! frontend gone without a word, each forced by the script.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use daemon_proto::v1;
use run_ports::{
    Exit, Launch, LaunchAt, LaunchFailure, LaunchKind, Limits, LockProbe, ProgramNotFound,
    RunLocks, RunnerLauncher, Stdio, TurnCommand,
};

use run_application::{Done, RunError};

use super::{
    Created, FrontendReports, Frontended, Placed, PreparedLaunches, Seen, TerminalHost,
    TerminalRequest, Terminals, Told, Waits, START_WITHIN,
};
use crate::reports::RunRecord;

/// Reports as the run's stream holds them at each read, in turn; the last
/// is held after.
struct Script(Mutex<VecDeque<Seen>>);

impl Script {
    fn of(seen: Vec<Seen>) -> Arc<Script> {
        Arc::new(Script(Mutex::new(seen.into())))
    }
}

impl FrontendReports for Script {
    fn seen(&self, _: &LaunchAt) -> Seen {
        let mut seen = self.0.lock().unwrap();
        if seen.len() > 1 {
            seen.pop_front().unwrap()
        } else {
            seen.front().cloned().unwrap_or_default()
        }
    }
}

#[derive(Default)]
struct Clock(Mutex<Duration>);

impl Waits for Clock {
    fn elapsed(&self) -> Duration {
        *self.0.lock().unwrap()
    }

    fn wait(&self, pause: Duration) {
        *self.0.lock().unwrap() += pause;
    }
}

/// The session's lock as the frontend holds it: held, or let go.
struct Locks(LockProbe);

impl RunLocks for Locks {
    fn hold_run(&self, _: &str) -> Result<run_ports::HeldLock, run_ports::LockError> {
        unreachable!()
    }

    fn probe(&self, _: &str) -> LockProbe {
        unreachable!()
    }

    fn session(&self, project_dir: &str, harp: &str) -> LockProbe {
        assert_eq!((project_dir, harp), ("/work", "amber-quiet-heron"));
        self.0
    }
}

/// A finder that finds every program under /bin.
struct Finder;

impl RunnerLauncher for Finder {
    fn launch(
        &self,
        _: &TurnCommand,
        _: &Limits,
    ) -> Result<Box<dyn run_ports::Running>, LaunchFailure> {
        unreachable!()
    }

    fn launch_terminal(
        &self,
        _: &TurnCommand,
    ) -> Result<Box<dyn run_ports::Running>, LaunchFailure> {
        unreachable!()
    }

    fn find_program(&self, command: &TurnCommand) -> Result<String, ProgramNotFound> {
        Ok(format!("/bin/{}", command.program))
    }
}

/// What the hosting threads recorded: the stops, in order.
#[derive(Default)]
struct Recording {
    noticed: Mutex<Vec<(String, usize)>>,
    stops: Mutex<Vec<(String, String)>>,
}

impl RunRecord for Recording {
    fn noticed(&self, run: &str, notices: &[&library_application::Notice]) {
        self.noticed
            .lock()
            .unwrap()
            .push((run.to_string(), notices.len()));
    }

    fn stop(&self, run: &str, reason: &str) {
        self.stops
            .lock()
            .unwrap()
            .push((run.to_string(), reason.to_string()));
    }
}

/// A host that tells, inside its own call, what it is scripted to: each
/// session prepared as its run (`Some`), or ended before its launch
/// (`None`); it keeps each `Told`, so the test ends it. Every order is
/// forced, none waited for.
#[derive(Default)]
struct Host {
    script: Mutex<VecDeque<Option<String>>>,
    told: Mutex<Vec<Told>>,
}

impl TerminalHost for Arc<Host> {
    fn host(&self, _: TerminalRequest, told: Told) -> Option<std::thread::JoinHandle<()>> {
        match self.script.lock().unwrap().pop_front().flatten() {
            Some(run) => told.prepared(placed(&run)),
            None => told.done(&not_started()),
        }
        self.told.lock().unwrap().push(told);
        None
    }

    fn launch_of(&self, _: &str) -> Option<Launch> {
        Some(launch())
    }
}

/// The launches recorded, as the stream would hold them.
#[derive(Default)]
struct Recorded(Mutex<Vec<Launch>>);

impl PreparedLaunches for Recorded {
    fn record(&self, launch: &Launch) -> Result<(), LaunchFailure> {
        self.0.lock().unwrap().push(launch.clone());
        Ok(())
    }
}

fn placed(run: &str) -> Placed {
    Placed {
        run: run.to_string(),
        name: "projects/p/sessions/amber-quiet-heron".to_string(),
        engine: "claude-code".to_string(),
        notices: Vec::new(),
    }
}

fn launch() -> Launch {
    let mut launch = Launch::new(
        LaunchKind::Terminal,
        "claude-code",
        Stdio::Inherit,
        TurnCommand::new("/bin/claude"),
    );
    launch.at.harp = "amber-quiet-heron".to_string();
    launch.at.run = "run-1".to_string();
    launch
}

fn frontended(told: Told, reports: Arc<Script>, lock: LockProbe) -> (Frontended, Arc<Clock>) {
    let (frontended, clock, _) = recording(told, reports, lock);
    (frontended, clock)
}

fn recording(
    told: Told,
    reports: Arc<Script>,
    lock: LockProbe,
) -> (Frontended, Arc<Clock>, Arc<Recorded>) {
    let recorded = Arc::new(Recorded::default());
    let clock = Arc::new(Clock::default());
    let frontended = Frontended {
        told,
        project_harp: "calm-quiet-otter".to_string(),
        reports,
        launches: Arc::clone(&recorded) as Arc<dyn PreparedLaunches>,
        waits: Arc::clone(&clock) as Arc<dyn Waits>,
        locks: Arc::new(Locks(lock)),
        project_dir: "/work".to_string(),
        lock_path: Arc::new(|harp: &str| format!("/work/.ctxloom/sessions/{harp}/session.lock")),
        finder: Arc::new(Finder),
    };
    (frontended, clock, recorded)
}

fn limits() -> Limits {
    Limits::new(Duration::from_secs(1))
}

/// A session prepared as `run-1`, whose reports and stops go to `record`.
fn told_in(record: &Arc<Recording>) -> Told {
    Told {
        reply: Arc::default(),
        creator: std::thread::current(),
        prepared: Arc::new(Mutex::new(Some(placed("run-1")))),
        noticed: Arc::default(),
        stopped: Arc::default(),
        record: Arc::clone(record) as Arc<dyn RunRecord>,
    }
}

fn told() -> Told {
    told_in(&Arc::default())
}

/// A session that ended before its launch was ready.
fn not_started() -> Done<()> {
    Done {
        result: Err(RunError::NotStarted {
            detail: "no thread".to_string(),
        }),
        notices: Vec::new(),
    }
}

fn started(pid: u32) -> Seen {
    Seen {
        started: Some(pid),
        ..Seen::default()
    }
}

fn exited(code: i32) -> Seen {
    Seen {
        started: Some(7),
        exited: Some(Exit {
            code: Some(code),
            signal: None,
        }),
        ..Seen::default()
    }
}

#[test]
fn test_the_launch_is_handed_over_with_the_session_lock_and_its_start_is_the_frontend_s_pid() {
    let told = told();
    let reports = Script::of(vec![Seen::default(), Seen::default(), started(4242)]);
    let (frontended, clock, recorded) = recording(told.clone(), reports, LockProbe::Held);
    let running = frontended.start(&launch(), &limits()).unwrap();
    assert_eq!(running.pid(), 4242);
    // It waited for the report, polling.
    assert_eq!(clock.elapsed(), super::POLL * 2);
    let placed = told.prepared.lock().unwrap().clone().unwrap();
    assert_eq!(
        placed,
        Placed {
            run: "run-1".to_string(),
            name: "projects/calm-quiet-otter/sessions/amber-quiet-heron".to_string(),
            engine: "claude-code".to_string(),
            notices: Vec::new(),
        }
    );
    let mut expected = launch();
    expected.session_lock = "/work/.ctxloom/sessions/amber-quiet-heron/session.lock".to_string();
    expected.at.project_id = "calm-quiet-otter".to_string();
    assert_eq!(
        *recorded.0.lock().unwrap(),
        [expected],
        "recorded, not handed"
    );
}

#[test]
fn test_a_launch_the_frontend_never_started_is_its_failure() {
    let reports = Script::of(vec![Seen {
        failed: Some(LaunchFailure {
            deterministic: true,
            detail: "no such program".to_string(),
        }),
        ..Seen::default()
    }]);
    let (frontended, _) = frontended(told(), reports, LockProbe::Held);
    let failure = frontended.start(&launch(), &limits()).err().unwrap();
    assert!(failure.deterministic);
    assert_eq!(failure.detail, "no such program");
}

#[test]
fn test_a_frontend_that_never_reports_its_start_is_given_up_after_the_bound() {
    let reports = Script::of(vec![Seen::default()]);
    let (frontended, clock) = frontended(told(), reports, LockProbe::Free);
    let failure = frontended.start(&launch(), &limits()).err().unwrap();
    assert!(!failure.deterministic);
    assert!(failure.detail.contains("within 1m"), "{}", failure.detail);
    assert!(clock.elapsed() >= START_WITHIN);
    assert!(clock.elapsed() < START_WITHIN + super::POLL * 2);
}

#[test]
fn test_the_exit_is_the_frontend_s_report() {
    let reports = Script::of(vec![started(7), started(7), exited(3)]);
    let (frontended, _) = frontended(told(), reports, LockProbe::Held);
    let running = frontended.start(&launch(), &limits()).unwrap();
    let output = running.finish().unwrap();
    assert_eq!(output.exit.code, Some(3));
    assert_eq!(output.exit.signal, None);
}

#[test]
fn test_a_frontend_gone_without_its_exit_report_ended_as_a_kill() {
    let reports = Script::of(vec![started(7)]);
    let (frontended, _) = frontended(told(), reports, LockProbe::Free);
    let running = frontended.start(&launch(), &limits()).unwrap();
    let output = running.finish().unwrap();
    assert_eq!(output.exit.code, None);
    assert_eq!(output.exit.signal, Some(9));
}

#[test]
fn test_an_exit_reported_as_the_frontend_lets_its_lock_go_is_its_exit() {
    // The frontend records its exit, then lets go: a read that found the
    // lock free reads again, and finds the exit.
    let reports = Script::of(vec![started(7), started(7), exited(0)]);
    let (frontended, _) = frontended(told(), reports, LockProbe::Free);
    let running = frontended.start(&launch(), &limits()).unwrap();
    assert_eq!(running.finish().unwrap().exit.code, Some(0));
}

#[test]
fn test_the_session_closed_tells_the_frontend_to_stop_once() {
    let record = Arc::new(Recording::default());
    let told = told_in(&record);
    let closed = Seen {
        started: Some(7),
        closed: true,
        ..Seen::default()
    };
    let reports = Script::of(vec![
        started(7),
        closed.clone(),
        closed.clone(),
        Seen {
            closed: true,
            ..exited(143)
        },
    ]);
    let (frontended, _) = frontended(told.clone(), reports, LockProbe::Held);
    let running = frontended.start(&launch(), &limits()).unwrap();
    assert_eq!(running.finish().unwrap().exit.code, Some(143));
    assert_eq!(
        *record.stops.lock().unwrap(),
        [("run-1".to_string(), "closed".to_string())],
        "recorded on the run's stream, once"
    );
}

#[test]
fn test_a_turn_or_a_child_is_not_this_launcher_s() {
    let (frontended, _) = frontended(told(), Script::of(Vec::new()), LockProbe::Held);
    let mut child = launch();
    child.kind = LaunchKind::Child;
    assert!(frontended.start(&child, &limits()).is_err());
    assert!(frontended
        .launch(&TurnCommand::new("claude"), &limits())
        .is_err());
    assert!(frontended
        .launch_terminal(&TurnCommand::new("claude"))
        .is_err());
    assert_eq!(
        frontended
            .find_program(&TurnCommand::new("claude"))
            .unwrap(),
        "/bin/claude"
    );
}

fn host(script: Vec<Option<&str>>) -> (Arc<Host>, Terminals, Arc<Recording>) {
    let host = Arc::new(Host::default());
    *host.script.lock().unwrap() = script.into_iter().map(|r| r.map(str::to_string)).collect();
    let record = Arc::new(Recording::default());
    let terminals = Terminals::new(
        Box::new(Arc::clone(&host)),
        Arc::clone(&record) as Arc<dyn RunRecord>,
    );
    (host, terminals, record)
}

fn last_told(host: &Host) -> Told {
    host.told.lock().unwrap().last().cloned().unwrap()
}

#[test]
fn test_create_answers_the_prepared_launch_and_a_stop_is_recorded_on_the_run() {
    let (host, terminals, record) = host(vec![Some("run-1")]);
    let created = terminals.create(TerminalRequest::default());
    assert_eq!(
        created,
        Created::Prepared(placed("run-1"), Box::new(launch()))
    );
    let told = last_told(&host);
    told.stop("closed");
    told.done(&Done::<()> {
        result: Ok(()),
        notices: Vec::new(),
    });
    assert_eq!(
        *record.stops.lock().unwrap(),
        [("run-1".to_string(), "closed".to_string())]
    );
}

#[test]
fn test_a_stop_told_twice_is_one_stop() {
    let (host, terminals, record) = host(vec![Some("run-1")]);
    terminals.create(TerminalRequest::default());
    let told = last_told(&host);
    told.stop("closed");
    told.stop("closed");
    assert_eq!(record.stops.lock().unwrap().len(), 1);
}

#[test]
fn test_a_session_that_ended_before_its_launch_answers_its_end_and_records_nothing() {
    let (_, terminals, record) = host(vec![None]);
    let Created::Ended(events) = terminals.create(TerminalRequest::default()) else {
        panic!("it ended");
    };
    assert_eq!(events.len(), 1);
    assert!(matches!(
        events[0].event,
        Some(v1::run_event::Event::End(_))
    ));
    let _ = record;
}

// What the daemon says after its frontend's exit is the run's own fact, once:
// the checkout it could not take and the workspace it could not have, and
// nothing it said before the terminal started.
#[test]
fn test_what_a_session_says_after_its_exit_is_recorded_on_its_run() {
    use library_application::Notice;
    let (host, terminals, record) = host(vec![Some("run-1")]);
    terminals.create(TerminalRequest::default());
    let told = last_told(&host);
    told.done(&Done::<()> {
        result: Ok(()),
        notices: vec![
            Notice::text("said before the terminal started"),
            Notice::CheckoutLeft {
                path: "/work/wt".to_string(),
                branch: "ctxloom/h/a".to_string(),
                reason: "it holds work".to_string(),
            },
            Notice::WorkspaceUnavailable {
                reason: "not a repository".to_string(),
            },
        ],
    });
    assert_eq!(
        *record.noticed.lock().unwrap(),
        [("run-1".to_string(), 2)],
        "the two said after the exit, on its run"
    );
}
