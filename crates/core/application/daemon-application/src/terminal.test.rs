//! A session the daemon prepares: its launch handed over and answered, its
//! start and exit the frontend's reports and its close told as a stop, each
//! forced by the script. A frontend gone without a word is its run's lease
//! lapsing, which the scheduler's alarm records as the run's end (the
//! daemon's tests), never anything this launcher probes.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use daemon_proto::v1;
use run_ports::{
    Exit, Launch, LaunchAt, LaunchFailure, LaunchKind, Limits, ProgramNotFound, RunnerLauncher,
    Stdio, TurnCommand,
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

/// The wait's time and its commits. Only a commit or a deadline ends a wait:
/// `commits` is how many commits will land, each ending one wait at once. A
/// wait with no deadline and no commit left would never end, so it panics.
#[derive(Default)]
struct Clock {
    now: Mutex<Duration>,
    pauses: Mutex<Vec<Option<Duration>>>,
    armed: Mutex<usize>,
    commits: Mutex<usize>,
}

impl Clock {
    /// A clock over which `commits` commits will land.
    fn with_commits(commits: usize) -> Clock {
        Clock {
            commits: Mutex::new(commits),
            ..Clock::default()
        }
    }
}

impl Waits for Clock {
    fn elapsed(&self) -> Duration {
        *self.now.lock().unwrap()
    }

    fn arm(&self) {
        *self.armed.lock().unwrap() += 1;
    }

    fn wait(&self, deadline: Option<Duration>) {
        self.pauses.lock().unwrap().push(deadline);
        let mut commits = self.commits.lock().unwrap();
        if *commits > 0 {
            *commits -= 1;
            return;
        }
        let deadline = deadline.expect("a wait with no deadline and no commit coming never ends");
        *self.now.lock().unwrap() += deadline;
    }
}

/// A finder that finds every program under /bin.
struct Finder;

impl RunnerLauncher for Finder {
    fn launch_piped(
        &self,
        _: &run_ports::TurnCommand,
    ) -> Result<run_ports::PipedProcess, run_ports::LaunchFailure> {
        unreachable!("this fake hosts no piped process")
    }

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

/// A frontended launcher over `reports`, one commit landing for each report
/// after the first the script holds (each report is a commit's doing).
fn frontended(told: Told, reports: Arc<Script>) -> (Frontended, Arc<Clock>) {
    let (frontended, clock, _) = recording(told, reports);
    (frontended, clock)
}

fn recording(told: Told, reports: Arc<Script>) -> (Frontended, Arc<Clock>, Arc<Recorded>) {
    let commits = reports.0.lock().unwrap().len().saturating_sub(1);
    recording_with(told, reports, Clock::with_commits(commits))
}

fn recording_with(
    told: Told,
    reports: Arc<Script>,
    clock: Clock,
) -> (Frontended, Arc<Clock>, Arc<Recorded>) {
    let recorded = Arc::new(Recorded::default());
    let clock = Arc::new(clock);
    let frontended = Frontended {
        told,
        project_harp: "calm-quiet-otter".to_string(),
        reports,
        launches: Arc::clone(&recorded) as Arc<dyn PreparedLaunches>,
        waits: Arc::clone(&clock) as Arc<dyn Waits>,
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

/// A terminal launch is recorded with the session lock path and project id, not
/// spawned; the run's start is the pid the frontend reports once it does,
/// waited for on the store's commits.
#[test]
fn test_the_launch_is_handed_over_with_the_session_lock_and_its_start_is_the_frontend_s_pid() {
    let told = told();
    let reports = Script::of(vec![Seen::default(), Seen::default(), started(4242)]);
    let (frontended, clock, recorded) = recording(told.clone(), reports);
    let running = frontended.start(&launch(), &limits()).unwrap();
    assert_eq!(running.pid(), 4242);
    // It waited for the report on the store's commits: no time passed.
    assert_eq!(clock.elapsed(), Duration::ZERO);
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

/// A launch the frontend reports as failed to start comes back as that failure,
/// keeping its deterministic flag and detail.
#[test]
fn test_a_launch_the_frontend_never_started_is_its_failure() {
    let reports = Script::of(vec![Seen {
        failed: Some(LaunchFailure {
            deterministic: true,
            detail: "no such program".to_string(),
        }),
        ..Seen::default()
    }]);
    let (frontended, _) = frontended(told(), reports);
    let failure = frontended.start(&launch(), &limits()).err().unwrap();
    assert!(failure.deterministic);
    assert_eq!(failure.detail, "no such program");
}

/// A frontend that never reports its start is given up on after the start
/// bound, as a non-deterministic failure naming the time waited.
#[test]
fn test_a_frontend_that_never_reports_its_start_is_given_up_after_the_bound() {
    let reports = Script::of(vec![Seen::default()]);
    let (frontended, clock) = frontended(told(), reports);
    let failure = frontended.start(&launch(), &limits()).err().unwrap();
    assert!(!failure.deterministic);
    assert!(failure.detail.contains("within 5m"), "{}", failure.detail);
    // One timed wait to the deadline, not periodic wakes.
    assert_eq!(clock.elapsed(), START_WITHIN);
    assert_eq!(*clock.pauses.lock().unwrap(), [Some(START_WITHIN)]);
}

/// The start wait's deadline counts from the start, across the commits that
/// wake it: each wait is for what is left, and the give-up still lands at
/// the bound.
#[test]
fn test_the_start_deadline_is_the_time_left_after_a_commit() {
    let reports = Script::of(vec![Seen::default(), Seen::default()]);
    let (frontended, clock, _) = recording_with(told(), reports, Clock::with_commits(1));
    // The commit ends the first wait at once, then time runs to the bound.
    let failure = frontended.start(&launch(), &limits()).err().unwrap();
    assert!(!failure.deterministic);
    assert_eq!(clock.elapsed(), START_WITHIN);
    assert_eq!(
        *clock.pauses.lock().unwrap(),
        [Some(START_WITHIN), Some(START_WITHIN)]
    );
}

/// A session waiting for its frontend's exit is woken by a commit alone: no
/// timer would end a wait here (the fake panics on a deadline-less wait with
/// no commit left), so a report that is not a commit would hang it.
#[test]
fn test_the_exit_wait_is_ended_by_a_commit_alone() {
    let reports = Script::of(vec![started(7), started(7), started(7), exited(3)]);
    let (frontended, clock, _) = recording_with(told(), reports, Clock::with_commits(2));
    let running = frontended.start(&launch(), &limits()).unwrap();
    running.finish().unwrap();
    assert_eq!(clock.elapsed(), Duration::ZERO);
    assert_eq!(*clock.pauses.lock().unwrap(), [None, None]);
}

/// An exit wait with no commit coming never ends: nothing but a commit wakes it.
#[test]
#[should_panic(expected = "never ends")]
fn test_the_exit_wait_has_no_timer_to_end_it() {
    let reports = Script::of(vec![started(7), started(7), exited(3)]);
    let (frontended, _, _) = recording_with(told(), reports, Clock::with_commits(0));
    let running = frontended.start(&launch(), &limits()).unwrap();
    let _ = running.finish();
}

/// The run's exit status is the one the frontend reported, code and signal.
#[test]
fn test_the_exit_is_the_frontend_s_report() {
    let reports = Script::of(vec![started(7), started(7), exited(3)]);
    let (frontended, _) = frontended(told(), reports);
    let running = frontended.start(&launch(), &limits()).unwrap();
    let output = running.finish().unwrap();
    assert_eq!(output.exit.code, Some(3));
    assert_eq!(output.exit.signal, None);
}

/// An idle frontend waits on the store's commit alone, with no deadline and
/// no poll, and each read is armed before it is made so a
/// commit between the read and the wait is not missed.
#[test]
fn test_a_waiting_frontend_arms_before_each_read_and_waits_on_commits() {
    let reports = Script::of(vec![started(7), started(7), started(7), exited(3)]);
    let (frontended, clock) = frontended(told(), reports);
    let running = frontended.start(&launch(), &limits()).unwrap();
    let armed_before_finish = *clock.armed.lock().unwrap();
    running.finish().unwrap();
    let pauses = clock.pauses.lock().unwrap().clone();
    assert_eq!(pauses.len(), 2, "one wait per read that found no exit");
    assert!(pauses.iter().all(Option::is_none), "{pauses:?}");
    assert_eq!(*clock.armed.lock().unwrap() - armed_before_finish, 3);
}

/// A session closed while its frontend runs records one stop on the run's
/// stream, however many reads still see it closed.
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
    let (frontended, _) = frontended(told.clone(), reports);
    let running = frontended.start(&launch(), &limits()).unwrap();
    assert_eq!(running.finish().unwrap().exit.code, Some(143));
    assert_eq!(
        *record.stops.lock().unwrap(),
        [("run-1".to_string(), "closed".to_string())],
        "recorded on the run's stream, once"
    );
}

/// The frontend launcher refuses a child launch and any turn or terminal
/// launch, and only answers program lookups.
#[test]
fn test_a_turn_or_a_child_is_not_this_launcher_s() {
    let (frontended, _) = frontended(told(), Script::of(Vec::new()));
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

/// Creating a terminal session answers its prepared run and launch, and a stop
/// told through it is recorded on that run.
#[test]
fn test_create_answers_the_prepared_launch_and_a_stop_is_recorded_on_the_run() {
    let (host, terminals, record) = host(vec![Some("run-1")]);
    let created = terminals.create(TerminalRequest::default());
    assert_eq!(
        created,
        Created::Prepared(placed("run-1"), Box::new(launch()), None)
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

/// Telling a stop twice records it once.
#[test]
fn test_a_stop_told_twice_is_one_stop() {
    let (host, terminals, record) = host(vec![Some("run-1")]);
    terminals.create(TerminalRequest::default());
    let told = last_told(&host);
    told.stop("closed");
    told.stop("closed");
    assert_eq!(record.stops.lock().unwrap().len(), 1);
}

/// A session that ended before its launch was ready answers its create call
/// with its end event alone.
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
    assert!(record.noticed.lock().unwrap().is_empty(), "no run was told");
    assert!(
        record.stops.lock().unwrap().is_empty(),
        "no run was stopped"
    );
}

/// What the daemon says after its frontend's exit is the run's own fact, once:
/// the checkout it could not take and the workspace it could not have, and
/// nothing it said before the terminal started.
#[test]
fn test_what_a_session_says_after_its_exit_is_recorded_on_its_run() {
    use library_application::Notice;
    let (host, terminals, record) = host(vec![Some("run-1")]);
    terminals.create(TerminalRequest::default());
    let told = last_told(&host);
    told.done(&Done::<()> {
        result: Ok(()),
        notices: vec![
            Notice::AgentNotDefinedYet {
                agent: "said before the terminal started".to_string(),
            },
            Notice::CheckoutLeft {
                path: "/work/wt".to_string(),
                branch: "ctxloom/h/a".to_string(),
                reason: "it holds work".to_string(),
            },
            Notice::CheckoutLeft {
                path: "/work/wt2".to_string(),
                branch: "ctxloom/h/b".to_string(),
                reason: "it holds work".to_string(),
            },
        ],
    });
    assert_eq!(
        *record.noticed.lock().unwrap(),
        [("run-1".to_string(), 2)],
        "the two said after the exit, on its run"
    );
}

/// Mints a token the test knows, or fails to record it.
struct Credentials(Result<run_ports::Token, String>);

impl super::RunCredentials for Credentials {
    fn bootstrap(&self, _: &str) -> Result<run_ports::Token, String> {
        self.0.clone()
    }
}

/// With a credential source, a prepared session answers the bearer its frontend attaches with: the run's bootstrap token composed with the run.
#[test]
fn test_create_answers_the_bootstrap_bearer_when_credentials_are_minted() {
    let (_, terminals, _) = host(vec![Some("run-1")]);
    let token = run_ports::Token::from_bytes([7; 32]);
    let terminals = terminals.with_credentials(Arc::new(Credentials(Ok(token.clone()))));
    let created = terminals.create(TerminalRequest::default());
    let bearer = run_ports::Bearer::compose("run-1", &token)
        .expose()
        .to_string();
    assert_eq!(
        created,
        Created::Prepared(placed("run-1"), Box::new(launch()), Some(bearer))
    );
}

/// A bootstrap token that could not be recorded ends the run before it starts, with the reason, and answers no launch.
#[test]
fn test_create_ends_the_run_when_its_bootstrap_token_cannot_be_recorded() {
    let (_, terminals, _) = host(vec![Some("run-1")]);
    let terminals = terminals.with_credentials(Arc::new(Credentials(Err("unrecorded".into()))));
    assert!(matches!(
        terminals.create(TerminalRequest::default()),
        Created::Ended(_)
    ));
}

/// The bootstrap mint records the token's digest on the run's stream before handing the token out, so the runner gate admits its exchange: one more page on the run.
#[tokio::test]
async fn test_record_bootstrap_records_the_digest_on_the_run_before_returning_the_token() {
    use run_launcher::fakes::{enqueued, run_pages, TestEdge, HARP, SESSION};
    struct Fixed;
    impl run_ports::TokenSource for Fixed {
        fn mint(&self) -> run_ports::Token {
            run_ports::Token::from_bytes([9; 32])
        }
    }
    let edge = TestEdge::new();
    enqueued(&edge, SESSION, HARP).await;
    let before = run_pages(&edge, SESSION).await.len();
    let run = runs::run_root(SESSION, 1);
    let token = crate::record_bootstrap(&edge, &Fixed, &run).await.unwrap();
    assert_eq!(token, run_ports::Token::from_bytes([9; 32]));
    assert_eq!(run_pages(&edge, SESSION).await.len(), before + 1);
}
