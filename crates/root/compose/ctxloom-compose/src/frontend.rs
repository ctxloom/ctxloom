//! The interactive session as the user's daemon prepares it and its
//! frontend starts it (U5: T9, S3, S17, S20), wired.
//!
//! The DAEMON's half ([`HostedTerminals`]): each session on a thread of its
//! own, the run use case's `Runs::interactive` over the daemon's one store,
//! in the environment and working directory its client sent (S7), planned,
//! enqueued, named, minted and set up exactly as before, its runner the
//! daemon-application's `Frontended`: the one launch handed to the client
//! that asked, the frontend's start and exit read from the run's stream
//! ([`StoreReports`]), the session's lock the frontend's.
//!
//! The FRONTEND's half ([`client_terminal`], the command `ctxloom run`, and
//! init's interview): its project resolved and named by the daemon, the
//! daemon reached (started if none serves, S16; none, exit 32 before
//! anything is planned), `CreateRun{TERMINAL}` answered with the launch,
//! then `run_control::frontend` over this host: the session's lock taken,
//! the TUI started on this terminal with exactly the launch's
//! program, arguments, environment and directory (`run_terminal`), its
//! start and exit reported as the run's facts to whichever daemon serves
//! (found, or started), each ONE attempt behind what the session's hold
//! holds, and HELD there (as a hook's facts are) when no up-to-date daemon
//! takes it, for the next report or any command's flush to deliver in
//! order (slice 4, a daemon dying under a live TUI; [`DaemonReports`]).
//! While the TUI runs, the run's `WatchRun` is followed (reopened on the
//! next daemon when one dies): a `stop` asks the TUI to stop, then kills it
//! after the grace (S20), and once the TUI is over the run's last notices
//! and its end are read, for a while. SIGHUP and SIGTERM stop the TUI too
//! (ruling 114); a SIGINT is the terminal's, and the engine's.
//!
//! Nothing here opens the store in the command's process (T1).

use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::{Duration, Instant};

use angzarr_embedded::v1::{ReferenceBook, Uuid};
use client_args::Flags;
use coded_diagnostic::Diagnostic as _;
use daemon_api_client::Backoff;
use daemon_ports::{Called, DaemonApi, Daemons, RunEvents};
use daemon_proto::v1;
use host_launcher::HostLauncher;
use library_application::Notice;
use run_control::frontend::{Frontend, Prepared, Report, Reported, Reports, Terminal};
use run_control::{client, Done, Ended, OneShot, RunControlError};
use run_ports::{BoxFuture, Launch, LaunchFailure, Limits, Running};

use crate::daemon::Reach;
use crate::signals::{self, Heard};
use crate::Wiring;

/// How long, once the TUI is over and its exit reported, the run's last
/// notices and its end are waited for.
const LAST_WORD: Duration = Duration::from_secs(10);

/// The stack of the thread a prepared session is driven on, as a main
/// thread's is.
pub const SESSION_STACK: usize = 16 * 1024 * 1024;

/// The runtime the frontend runs on: multi-thread, so the run's watch and
/// its reports make progress while the TUI is waited for on a blocking
/// thread ([`run_ports::Running::finish`] blocks).
pub fn run_runtime() -> std::io::Result<tokio::runtime::Runtime> {
    crate::daemon::runtime::build(1)
}

// --------------------------------------------------------- the frontend's

/// `ctxloom run` (and init's interview) as the frontend of the session the
/// user's daemon prepares (U5, T9): see the module.
pub fn client_terminal(
    wiring: &Wiring,
    stamp: &str,
    flags: &Flags,
    request: &OneShot,
) -> Done<Ended> {
    let refused = |error: RunControlError| Done {
        result: Err(error),
        notices: Vec::new(),
    };
    let prepared = match crate::oneshot::prepared(wiring, stamp, request) {
        Ok(prepared) => prepared,
        Err(error) => return refused(*error),
    };
    let runtime = match run_runtime() {
        Ok(runtime) => runtime,
        Err(e) => {
            return refused(RunControlError::NotStarted {
                detail: e.to_string(),
            })
        }
    };
    let (stop, heard) = (host_launcher::Stop::new(), Heard::default());
    let mut done = runtime.block_on(async {
        let mut said = Vec::new();
        let stopped = std::sync::Arc::new(Mutex::new(None::<StopCause>));
        // What a drain tells this frontend, and its stop, are commands on its
        // run's stream, which `terminal` follows in this future. Its notices
        // are written to stderr from here; no thread holds stderr's std lock
        // (the binary's `main` passes the handle, never its lock), so a write
        // from any thread completes. The signals it hears (ruling 114) are
        // made on the runtime, before anything is launched.
        let hearing = match wiring.fs().os().signals(&signals::HEARD) {
            Ok(signals) => Some(tokio::spawn(signals::forward(
                signals,
                &signals::STOP_SESSION,
                stop.clone(),
                heard.clone(),
            ))),
            Err(e) => {
                said.push(Notice::SignalsDeafSession {
                    cause: e.to_string(),
                });
                None
            }
        };
        let asked = crate::oneshot::asked_of(wiring, stamp, flags, prepared);
        let mut done = terminal(wiring, stamp, &asked, (&stop, &stopped)).await;
        if let Some(hearing) = hearing {
            hearing.abort();
        }
        let cause = *stopped
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(cause) = cause {
            said.push(cause.notice());
        }
        said.append(&mut done.notices);
        done.notices = said;
        done
    });
    heard.overrule(&mut done.result);
    done
}

/// Why a frontend stopped its TUI by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StopCause {
    /// A stop was recorded for its run (`ctxloom daemon stop`, or a drain's
    /// end).
    Asked,
}

impl StopCause {
    /// What the session's end says of why.
    fn notice(self) -> Notice {
        match self {
            StopCause::Asked => Notice::StoppedByDaemon,
        }
    }
}

/// `text` as a line of ctxloom's on this terminal's standard error (which
/// its human sees above the TUI). Written by the command's main thread
/// alone (see `client_terminal`).
pub(crate) fn show_on_stderr(text: &str) {
    use std::io::Write;
    let mut err = std::io::stderr();
    let _ = writeln!(err, "\r\nctxloom: {text}\r");
    let _ = err.flush();
}

/// `notice` in words, as the command's own end would say it: this shows on the
/// terminal while the TUI runs, before anything renders the command's notes.
fn words_of(notice: &Notice) -> String {
    let Ok(catalog) = presentation::Catalog::en_us(&crate::catalog_sources()) else {
        return coded_diagnostic::Report::of(notice).to_string();
    };
    let message = catalog.message(notice);
    match catalog.fix(notice) {
        Some(fix) => format!("{message}\r\n  note: {fix}"),
        None => message,
    }
}

/// The terminal's bell, rung on its standard error: a control character
/// that draws nothing, so it cannot land in the TUI's input box as a line
/// would. Written by the command's main thread alone.
fn ring_bell() {
    use std::io::Write;
    let mut err = std::io::stderr();
    let _ = err.write_all(b"\x07");
    let _ = err.flush();
}

/// The session: created, then started and followed (see the module).
async fn terminal(
    wiring: &Wiring,
    stamp: &str,
    asked: &client::Asked,
    (stop, stopped): (&host_launcher::Stop, &Mutex<Option<StopCause>>),
) -> Done<Ended> {
    let refused = |error: RunControlError, notices: Vec<Notice>| Done {
        result: Err(error),
        notices,
    };
    // H3: reaching the daemon delivers the home's holds first, at the
    // session's start (`Reach`'s flush on the way in).
    let reach = Reach::new(wiring, stamp);
    let api = match reach.reach().await {
        Ok(api) => api,
        Err(unreached) => return refused(RunControlError::Unreached(unreached), Vec::new()),
    };
    let mut create = client::create_request(asked);
    create.mode = v1::run::Mode::Terminal as i32;
    // The run is the frontend's from its enqueue: a daemon that starts before
    // the TUI does finds a live holder to give a grace.
    let holder = format!("frontend:{}", std::process::id());
    create.holder.clone_from(&holder);
    let run = match api.create_run(create).await {
        Ok(run) => run,
        Err(called) => return refused(RunControlError::Called(Box::new(called)), Vec::new()),
    };
    let mut notices: Vec<Notice> = run.notices.iter().map(client::noticed).collect();
    if let Some(end) = &run.end {
        let error = client::error_of(end).unwrap_or(RunControlError::NotStarted {
            detail: "the daemon ended the session before its launch".to_string(),
        });
        return refused(error, notices);
    }
    let Some(mut launch) = run
        .launch
        .as_ref()
        .and_then(daemon_api_client::launch::from_wire)
    else {
        return refused(
            RunControlError::NotStarted {
                detail: "the daemon answered no launch".to_string(),
            },
            notices,
        );
    };
    // A terminal run on claude is fed by this client: told where claude
    // listens for the messages it posts.
    let feeding = crate::frontend_feeds::Feeding::of(wiring, &run, &mut launch);
    #[cfg(feature = "test-support")]
    record_launch(wiring, &launch);
    #[cfg(feature = "test-support")]
    wait_at_the_gate(wiring);
    let prepared = Prepared {
        run: run.name.clone(),
        session: run.session.clone(),
        launch,
    };
    let reports = DaemonReports {
        env: Arc::clone(wiring.env()),
        fs: wiring.fs(),
        home: wiring.home().to_path_buf(),
        own: crate::daemon::own_stamp(wiring.env(), stamp).to_string(),
        session: prepared.session.clone(),
        reach: &reach,
    };
    let tty = Tty::capped(stop.clone(), wiring);
    let tui = tty.tui(&prepared);
    let lease_seconds = crate::daemon::lease_seconds(wiring.env());
    // The lock the daemon named in the launch: its project's id is the
    // daemon's to know, and `at.project_id` is not always it.
    let mut locks = liveness::LockAt::new(wiring.fs(), &prepared.launch.session_lock);
    let over = Over::default();
    let followed = Mutex::new(Followed::default());
    let engines = crate::library_build::advising_engines();
    let session = async {
        let mut frontend = Frontend {
            locks: &mut locks,
            terminal: &tty,
            reports: &reports,
            limits: Limits::new(crate::oneshot::TURN_DEADLINE),
            holder: holder.clone(),
            lease_seconds,
            engines: &engines,
        };
        let done = frontend.run(&prepared).await;
        over.set();
        done
    };
    let watch = (run.name.as_str(), holder.as_str());
    let told = (&over, &followed);
    let watched = both(
        both(
            follow(&reach, watch, (stop, stopped), (&over, &tui), &followed),
            tell_of_asks(&reach, &run.session, &over, (wiring, &followed)),
        ),
        crate::frontend_feeds::follow_run(&reach, wiring, feeding.as_ref(), (stop, stopped), told),
    );
    let (mut done, _) = both(session, watched).await;
    // What the engine's feed sent and could not confirm: said as the run ends.
    notices.extend(crate::frontend_feeds::unconfirmed(feeding.as_ref()));
    // H3: once the exit is reported, what the session's hooks held is
    // delivered too; what it set aside is said as the command ends.
    let flushed = crate::daemon::flush::flush_holds(wiring, stamp);
    crate::daemon::flush::to_say(crate::daemon::flush::notices(&flushed));
    let followed = followed.into_inner().unwrap_or_else(|e| e.into_inner());
    notices.extend(followed.notices);
    notices.append(&mut done.notices);
    done.notices = notices;
    // The daemon's own word on the run, once the TUI is over: an error of
    // its (the run's end not recorded) is the command's.
    if let Some(error) = followed.end.as_ref().and_then(client::error_of) {
        if done.result.is_ok() {
            done.result = Err(error);
        }
    }
    done
}

/// The TUI on this terminal: `run_terminal`, its wait on a blocking thread.
struct Tty {
    launcher: HostLauncher,
    /// Whether its TUI runs now.
    running: Arc<AtomicBool>,
}

/// The TUI, as what follows its run sees it.
struct Tui {
    harp: String,
    running: Arc<AtomicBool>,
}

impl Tty {
    /// The terminal's engine, in a memory-capped scope of its own where one
    /// can be had.
    fn capped(stop: host_launcher::Stop, wiring: &Wiring) -> Tty {
        Tty {
            launcher: crate::engine_scope::placed_by_home(HostLauncher::stopped_by(stop), wiring),
            running: Arc::default(),
        }
    }

    /// Its TUI, for what follows the run of `prepared`.
    fn tui(&self, prepared: &Prepared) -> Tui {
        Tui {
            harp: prepared.launch.at.harp.clone(),
            running: Arc::clone(&self.running),
        }
    }
}

impl Terminal for Tty {
    fn start(&self, launch: &Launch, limits: &Limits) -> Result<Box<dyn Running>, LaunchFailure> {
        let running = run_ports::RunnerLauncher::start(&self.launcher, launch, limits)?;
        self.running.store(true, Ordering::SeqCst);
        Ok(running)
    }

    fn wait(
        &self,
        running: Box<dyn Running>,
    ) -> BoxFuture<'_, Result<run_ports::TurnOutput, LaunchFailure>> {
        Box::pin(async move {
            let finished = tokio::task::spawn_blocking(move || running.finish())
                .await
                .unwrap_or_else(|e| {
                    Err(LaunchFailure {
                        deterministic: false,
                        detail: e.to_string(),
                    })
                });
            // Before the exit is reported: the end that report makes is the
            // run's normal one.
            self.running.store(false, Ordering::SeqCst);
            finished
        })
    }
}

/// How long one report may take in all: finding (or starting) the daemon
/// and delivering, a hook's bound (S16).
const REPORT_BOUND: Duration = crate::daemon::HOOK_BOUND;

/// The frontend's reports (slice 4, a daemon dying under a live TUI): each
/// ONE attempt, as a hook delivers, to the daemon serving this home (found,
/// or started and waited for), behind what the session's hold holds (it is
/// delivered first, in order), and HELD in the session's hold when no
/// up-to-date daemon takes it (`runs_application::Holding::report`).
struct DaemonReports<'a> {
    env: Arc<process_env::EnvSnapshot>,
    fs: Arc<dyn file_system::Fs>,
    home: PathBuf,
    /// This binary's stamp (a test's under test-support).
    own: String,
    /// The session's resource name.
    session: String,
    /// The daemon serving, asked whether the run is already over.
    reach: &'a Reach<'a>,
}

impl Reports for DaemonReports<'_> {
    /// The run is one the daemon holds, and its session is not live on it: ended, or gone on to a
    /// later incarnation. A run the daemon does not hold yet proves nothing.
    fn ended<'a>(&'a self, prepared: &'a Prepared) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            let Ok(Some(api)) = self.reach.serving().await else {
                return false;
            };
            let run = v1::GetRunRequest {
                name: prepared.run.clone(),
            };
            if api.get_run(run).await.is_err() {
                return false;
            }
            let asked = v1::GetSessionRequest {
                name: prepared.session.clone(),
                ..Default::default()
            };
            api.get_session(asked)
                .await
                .is_ok_and(|session| over_at(&session, prepared.launch.at.incarnation))
        })
    }

    fn deliver<'a>(&'a self, launch: &'a Launch, report: &'a Report) -> BoxFuture<'a, Reported> {
        let (env, fs, home) = (
            Arc::clone(&self.env),
            Arc::clone(&self.fs),
            self.home.clone(),
        );
        let (own, session) = (self.own.clone(), self.session.clone());
        let book = match report_book(launch, report) {
            Ok(book) => book,
            Err(invalid) => {
                return Box::pin(async move {
                    Reported::Lost {
                        why: format!("the report was not made: {invalid}"),
                    }
                })
            }
        };
        let (root, incarnation) = (launch.at.session.clone(), launch.at.incarnation);
        // A take is delivered to the daemon serving, or dropped: held in
        // the session's hold and flushed late it would extend a lease on
        // stale evidence.
        if matches!(report, Report::LeaseTaken { .. }) {
            return Box::pin(async move {
                tokio::task::spawn_blocking(move || renewed(&env, book))
                    .await
                    .unwrap_or_else(|e| Reported::Lost {
                        why: format!("the renewal\'s thread failed: {e}"),
                    })
            });
        }
        Box::pin(async move {
            // A delivery blocks (its sink has a runtime of its own), and the
            // spawn wait sleeps: a blocking thread.
            tokio::task::spawn_blocking(move || {
                let held = fact_spool::Spool::at_home(fs, &home);
                ReportAt {
                    env: &env,
                    held: &held,
                    own: &own,
                    session: &session,
                    root: &root,
                }
                .deliver(book, incarnation)
            })
            .await
            .unwrap_or_else(|e| Reported::Lost {
                why: format!("the report's thread failed: {e}"),
            })
        })
    }
}

/// Whether `session` says its run of `incarnation`, one its daemon holds, is over: a later one is
/// open, or this one is and the session is not live on it. An end the daemon only inferred (the
/// lease lapsed) reads as an unknown state, and is an end of the run all the same.
fn over_at(session: &v1::Session, incarnation: u32) -> bool {
    use v1::session::State;
    match session.incarnation.cmp(&incarnation) {
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => [State::Ended, State::Unknown]
            .iter()
            .any(|over| session.state == *over as i32),
        std::cmp::Ordering::Greater => true,
    }
}

/// One renewal's attempt: the daemon serving, found (or started) within the
/// report's bound, told it once; none found, or none answering, it is dropped.
fn renewed(env: &Arc<process_env::EnvSnapshot>, book: ReferenceBook) -> Reported {
    let clock = crate::capture::Deadline(Instant::now() + REPORT_BOUND);
    let Some(found) = crate::daemon::hook_daemon(env, crate::capture::spawn_wait(&clock)) else {
        return Reported::Lost {
            why: "no ctxloom daemon could be reached for the renewal".to_string(),
        };
    };
    let sink = crate::capture::daemon_sink(found, crate::daemon::own_offer(env));
    use run_ports::FactSink as _;
    Reported::Delivered(sink.deliver(book, None, REPORT_BOUND))
}

/// One report's attempt, over the session's hold.
struct ReportAt<'a, H: run_ports::HeldFacts> {
    env: &'a Arc<process_env::EnvSnapshot>,
    held: &'a H,
    own: &'a str,
    /// The session's resource name.
    session: &'a str,
    /// The session's stable id (text).
    root: &'a str,
}

impl<H: run_ports::HeldFacts> ReportAt<'_, H> {
    fn deliver(&self, book: ReferenceBook, incarnation: u32) -> Reported {
        let clock = crate::capture::Deadline(Instant::now() + REPORT_BOUND);
        let found = crate::daemon::hook_daemon(self.env, crate::capture::spawn_wait(&clock));
        let item = runs_application::RunReport {
            external_id: external_id_of(&book),
            book,
            incarnation,
        };
        let root = match sessions::parse_id(self.root) {
            Ok(root) => root,
            Err(invalid) => {
                return Reported::Lost {
                    why: format!("the report was not made: {invalid}"),
                }
            }
        };
        let session = Uuid::from_bytes(*root.as_bytes());
        let holding = runs_application::Holding::new(self.held, &clock, self.own, self.session)
            .offering(crate::daemon::own_offer(self.env));
        let report = match &found {
            Some(found) => {
                let sink =
                    crate::capture::daemon_sink(found.clone(), crate::daemon::own_offer(self.env));
                holding.report(
                    &session,
                    std::slice::from_ref(&item),
                    runs_application::Serving::Daemon {
                        stamp: &found.stamp,
                        sink: &sink,
                    },
                )
            }
            None => holding.report::<crate::capture::DaemonSink>(
                &session,
                std::slice::from_ref(&item),
                runs_application::Serving::Unreached {
                    why: format!(
                        "no ctxloom daemon could be reached or started within {}",
                        duration_text::format_exact(REPORT_BOUND)
                    ),
                },
            ),
        };
        // What its flush of the session's hold set aside is said as the
        // command ends, as a command's flush says it (H3).
        let flushed = crate::daemon::flush::Flushed::Done(vec![runs_application::SessionFlush {
            root,
            session: Some(self.session.to_string()),
            flushed: report.flushed.clone(),
            left: runs_application::Left::Nothing,
            outbox: report.outbox.clone(),
        }]);
        crate::daemon::flush::to_say(crate::daemon::flush::notices(&flushed));
        reported_of(report.own.first())
    }
}

/// What became of the report, as the frontend is told it.
fn reported_of(kept: Option<&runs_application::Kept>) -> Reported {
    use runs_application::Outcome;
    let Some(kept) = kept else {
        return Reported::Lost {
            why: "it was not made".to_string(),
        };
    };
    match &kept.outcome {
        Outcome::Delivered(delivery) => Reported::Delivered(delivery.clone()),
        Outcome::Held(why) => Reported::Held { why: held_why(why) },
        Outcome::HeldBehind => Reported::Held {
            why: "behind what the session's hold already holds".to_string(),
        },
        Outcome::NotHeld(not) => Reported::Lost {
            why: not_held_why(not),
        },
    }
}

/// Why a report was held, as the frontend says it.
fn held_why(why: &runs_application::Why) -> String {
    use runs_application::Why;
    match why {
        Why::Older { daemon, own } => {
            format!("the daemon serving ({daemon}) is older than this ctxloom ({own})")
        }
        Why::Unreached { why } => why.clone(),
        Why::Unsettled(_) => "the daemon did not answer it".to_string(),
        Why::OutOfTime => "its time was spent".to_string(),
    }
}

/// Why a report was neither recorded nor held.
fn not_held_why(not: &runs_application::NotHeld) -> String {
    use runs_application::NotHeld;
    match not {
        NotHeld::Full(_) => "the session's hold is full".to_string(),
        NotHeld::Failed(error) => error.to_string(),
        NotHeld::Foreign => "it is not a fact of this session".to_string(),
    }
}

/// The external id a fact's book carries.
fn external_id_of(book: &ReferenceBook) -> String {
    match book.page.as_ref().and_then(|page| page.provenance.as_ref()) {
        Some(angzarr_embedded::v1::fact_page::Provenance::External(origin)) => {
            origin.external_id.clone()
        }
        _ => String::new(),
    }
}

/// Under `test-support`, the frontend waits, before it takes the session's
/// lock and starts the TUI, while `<ctxloom home>/.ctxloom/test-frontend-gate`
/// is there (at most a minute): a test kills the daemon between the plan
/// and the start report (U5's start-report race), forced, never timed.
/// Compiled out of the shipped binary.
#[cfg(feature = "test-support")]
fn wait_at_the_gate(wiring: &Wiring) {
    let gate = wiring.home().join("test-frontend-gate");
    let until = Instant::now() + Duration::from_secs(60);
    while wiring.fs().exists(&gate).unwrap_or(false) && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The fact a report is, on the run's stream, keyed by its run as the
/// launcher keys its own (`started:<run>`, `exit:<run>`,
/// `launch-failed:<run>`): a report the daemon also records is one fact.
fn report_book(launch: &Launch, report: &Report) -> Result<ReferenceBook, sessions::IdInvalid> {
    let id = |text: &str| {
        let id = sessions::parse_id(text)?;
        Ok::<_, sessions::IdInvalid>(Uuid::from_bytes(*id.as_bytes()))
    };
    let who = runs_application::Identity {
        run: id(&launch.at.run)?,
        session: id(&launch.at.session)?,
        incarnation: launch.at.incarnation,
        harp: launch.at.harp.clone(),
        depth: 0,
    };
    Ok(match report {
        Report::Started { pid } => {
            runs_application::RunnerFact::RunnerStarted(runs::RecordRunnerStarted {
                runtime: launch.engine.clone(),
                workspace: launch.cwd.clone().unwrap_or_default(),
                pid: *pid,
            })
            .book(&who)
        }
        Report::Exited { code, signal } => {
            runs_application::RunnerFact::RunExited(runs::RecordRunExited {
                detail: String::new(),
                code: code.unwrap_or(0),
                signal: signal.unwrap_or(0),
                diagnosis: Default::default(),
            })
            .book(&who)
        }
        Report::NotStarted {
            deterministic,
            detail,
        } => runs_application::launch_failed_book(&who.run, *deterministic, detail),
        Report::LeaseTaken { holder, seconds } => {
            runs_application::lease_taken_book(&who.run, holder, *seconds)
        }
    })
}

/// Whether the TUI is over, once it is.
#[derive(Default)]
pub(crate) struct Over(std::sync::atomic::AtomicBool, tokio::sync::Notify);

impl Over {
    fn set(&self) {
        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        self.1.notify_waiters();
    }

    pub(crate) fn is_set(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// Once the TUI is over.
    pub(crate) async fn ended(&self) {
        while !self.is_set() {
            let notified = self.1.notified();
            if self.is_set() {
                break;
            }
            notified.await;
        }
    }

    /// Once the TUI is over, and [`LAST_WORD`] after.
    async fn and_last_word(&self) {
        self.ended().await;
        tokio::time::sleep(LAST_WORD).await;
    }
}

/// How many answers in a row of "not found" a watch is asked again after, at the
/// shared backoff (50 ms doubling to 2 s: about a minute), for a new daemon to
/// learn of the run: past it the run is taken to be gone, and said.
pub(crate) const UNKNOWN_RUN_TRIES: u32 = 30;

/// Whether the daemon refused a watch as naming a run it does not know: the typed
/// refusal `WatchRun` answers (the asks watch answers none, a project it
/// does not know being an empty list), read as the client reads every refusal.
pub(crate) fn is_not_found(called: &Called) -> bool {
    use daemon_api_contract::{ApiRejection, Rejection};
    matches!(called, Called::Refused { .. })
        && matches!(
            daemon_api_client::CallError::from(called.clone()),
            daemon_api_client::CallError::Refused(Rejection::Api(ApiRejection::RunNotFound { .. }))
        )
}

/// The notice for a watch the daemon went on not knowing.
pub(crate) fn not_found_notice(called: &Called) -> Notice {
    Notice::FollowNotFound {
        cause: coded_diagnostic::Report::of(&daemon_api_client::CallError::from(called.clone())),
    }
}

/// Wait `delay`, or until the TUI is over: a person who exits it is not kept
/// waiting on a backoff. The watch is then asked once more, so a daemon that
/// serves again by then still tells the run's last word.
async fn pause(delay: Duration, over: &Over) {
    let mut ended: Pin<Box<dyn Future<Output = ()> + Send + '_>> = Box::pin(over.ended());
    first(Box::pin(tokio::time::sleep(delay)), &mut ended).await;
}

/// What the run's watch said: its notices and its end.
#[derive(Default)]
pub(crate) struct Followed {
    notices: Vec<Notice>,
    end: Option<v1::RunEnd>,
}

/// Follow the run `name` for the TUI's life, and its last word after: a
/// `stop` asks the TUI to stop (`stop`); a broken watch (its daemon gone) is
/// opened again on the next daemon that serves, after the shared [`Backoff`]
/// that each watch opened restarts; a daemon that does not know the run (a
/// new one) is asked again, for a bounded while ([`UNKNOWN_RUN_TRIES`]), and said
/// when it never comes to know the run. It starts no daemon and waits for
/// none: it is polled in one future with the TUI's own, which a blocking
/// wait would hold still (the reports, each bounded, are what
/// start one).
async fn follow(
    reach: &Reach<'_>,
    (name, holder): (&str, &str),
    stoppers: (&host_launcher::Stop, &Mutex<Option<StopCause>>),
    ended: (&Over, &Tui),
    followed: &Mutex<Followed>,
) {
    let open = |from_position: u64| async move {
        let api = reach.serving().await.ok()??;
        Some(api.watch_run(watching(name, from_position, holder)).await)
    };
    follow_via(open, reach.backoff(), stoppers, ended, followed).await;
}

/// [`follow`], the daemon's watch opened by `open` (from a position).
async fn follow_via<Open, Opening>(
    mut open: Open,
    mut backoff: Backoff,
    (stop, stopped): (&host_launcher::Stop, &Mutex<Option<StopCause>>),
    (over, tui): (&Over, &Tui),
    followed: &Mutex<Followed>,
) where
    Open: FnMut(u64) -> Opening,
    Opening: Future<Output = Option<Result<Box<dyn RunEvents>, Called>>> + Send,
{
    let mut until: Pin<Box<dyn Future<Output = ()> + Send + '_>> = Box::pin(over.and_last_word());
    let mut pages = client::Pages::default();
    let mut told_refusal = false;
    let mut not_found = 0;
    loop {
        let from_position = pages.resume();
        let events = match first(Box::pin(open(from_position)), &mut until).await {
            First::Right(()) => return,
            First::Left(Some(Ok(events))) => {
                backoff.restart();
                not_found = 0;
                events
            }
            // A daemon of another build that does not accept this frontend's
            // offer: said at once, above the TUI, and again as the command
            // ends, never silently given up. It is tried again, for a daemon
            // that accepts may serve next.
            First::Left(Some(Err(called))) if refused_by_revision(&called).is_some() => {
                if let Some(notice) = refused_by_revision(&called) {
                    if !told_refusal {
                        told_refusal = true;
                        say_refused(followed, notice);
                    }
                }
                if over.is_set() {
                    return;
                }
                pause(backoff.next_delay(), over).await;
                continue;
            }
            // A new daemon whose board does not know the run yet: asked again,
            // for a bounded while, as one that cannot be reached is; a run it
            // goes on not knowing is gone, and said.
            First::Left(Some(Err(called))) if is_not_found(&called) => {
                not_found += 1;
                if not_found >= UNKNOWN_RUN_TRIES {
                    say_refused(followed, not_found_notice(&called));
                    return;
                }
                if over.is_set() {
                    return;
                }
                pause(backoff.next_delay(), over).await;
                continue;
            }
            // Not served (or refused otherwise): nothing more will be said of it.
            First::Left(Some(Err(Called::Refused { .. } | Called::Unimplemented { .. }))) => return,
            First::Left(_) => {
                if over.is_set() {
                    return;
                }
                pause(backoff.next_delay(), over).await;
                continue;
            }
        };
        let told = (followed, &mut pages);
        if heard_out(events, (stop, stopped), &mut until, told, tui).await {
            return;
        }
        if over.is_set() {
            return;
        }
        pages.reconnect();
        pause(backoff.next_delay(), over).await;
    }
}

/// The notice for a watch the serving daemon refused over the revision of
/// what this frontend offers (`ClientRevisionNewer`, `ClientRevisionUnliftable`
/// or `ClientRevisionUnoffered`, or a call on a package it did not offer): a
/// daemon of another build that does not accept this one's packages. Any other
/// answer is not about the offer: none.
pub(crate) fn refused_by_revision(called: &Called) -> Option<Notice> {
    use daemon_api_contract::{ApiRejection, Rejection};
    let Called::Refused { .. } = called else {
        return None;
    };
    let error = daemon_api_client::CallError::from(called.clone());
    match &error {
        daemon_api_client::CallError::Refused(Rejection::Api(
            ApiRejection::ClientRevisionNewer { .. }
            | ApiRejection::ClientRevisionUnliftable { .. }
            | ApiRejection::ClientRevisionUnoffered { .. }
            | ApiRejection::CallPackageUnoffered { .. },
        )) => Some(Notice::FollowRefused {
            cause: coded_diagnostic::Report::of(&error),
        }),
        _ => None,
    }
}

/// `notice`, a daemon's refusal of one of this frontend's watches, said at once
/// above the TUI and kept for the command's end. The frontend's watches are
/// refused together, so it is said once whichever says it first.
pub(crate) fn say_refused(followed: &Mutex<Followed>, notice: Notice) {
    if let Some(shown) = refusal_words(followed, notice) {
        show_on_stderr(&shown);
    }
}

/// What `notice`, a refused watch's, is shown as the first time one is kept;
/// none once one was.
fn refusal_words(followed: &Mutex<Followed>, notice: Notice) -> Option<String> {
    let mut followed = followed.lock().unwrap_or_else(|e| e.into_inner());
    let code = notice.code().to_string();
    if followed.notices.iter().any(|said| said.code() == code) {
        return None;
    }
    // Words first, for the person; the full coded report after them, to
    // search for (the repeat as the command ends is on purpose).
    let shown = format!(
        "{}\r\n  code: {}",
        words_of(&notice),
        coded_diagnostic::Report::of(&notice)
    );
    followed.notices.push(notice);
    Some(shown)
}

/// The watch of the run `name` from `from_position`, speaking for `holder`:
/// the daemon keeps the holder alive while the stream is open, and the lease's
/// time starts when it ends.
fn watching(name: &str, from_position: u64, holder: &str) -> v1::WatchRunRequest {
    v1::WatchRunRequest {
        name: name.to_string(),
        from_position,
        holder: holder.to_string(),
    }
}

/// Read `events` until their end (true), the bound `until` (true), or a
/// broken stream (false). An end heard while `tui` still runs is said at once
/// and the TUI left running (owner 2026-12-22): stopping it could lose the
/// human's work.
async fn heard_out(
    mut events: Box<dyn RunEvents>,
    (stop, stopped): (&host_launcher::Stop, &Mutex<Option<StopCause>>),
    until: &mut Pin<Box<dyn Future<Output = ()> + Send + '_>>,
    (followed, pages): (&Mutex<Followed>, &mut client::Pages),
    tui: &Tui,
) -> bool {
    loop {
        let next = match first(events.next(), until).await {
            First::Right(()) => return true,
            First::Left(next) => next,
        };
        let Some(Ok(event)) = next else {
            return false;
        };
        if !pages.admit(event.position) {
            continue;
        }
        let mut followed = followed.lock().unwrap_or_else(|e| e.into_inner());
        match event.event {
            Some(v1::run_event::Event::Stop(_)) => {
                *stopped.lock().unwrap_or_else(|e| e.into_inner()) = Some(StopCause::Asked);
                stop.request();
            }
            // What a drain told this frontend, a command on its run's
            // stream: shown on its terminal at once, above the TUI.
            Some(v1::run_event::Event::Told(text)) => show_on_stderr(&text),
            Some(v1::run_event::Event::Notice(notice)) => {
                followed.notices.push(client::noticed(&notice));
            }
            Some(v1::run_event::Event::End(end)) => {
                followed.end = Some(end);
                if tui.running.load(Ordering::SeqCst) {
                    let notice = Notice::RunEndedUnderTerminal {
                        harp: tui.harp.clone(),
                    };
                    show_on_stderr(&words_of(&notice));
                    followed.notices.push(notice);
                }
                pages.finish();
                return true;
            }
            Some(v1::run_event::Event::Reply(_)) | None => {}
        }
    }
}

/// For the TUI's life, hear from the daemon the permission asks waiting in
/// `session`'s whole project (whatever their root: a child's, a one-shot's
/// or another session's), and tell the human of each new one, once: the bell
/// ([`frontend_asks`]), and no line, for the TUI owns the terminal (the count
/// is the statusline's). The daemon pushes them on one `WatchApprovals`
/// stream; a quiet terminal asks it for nothing, and the stream is opened
/// again only when it breaks. It runs in the command's own future beside the
/// TUI, as the stop watch does. It asks the daemon serving and starts none (a daemon that is not there has no asks to tell of).
async fn tell_of_asks(
    reach: &Reach<'_>,
    session: &str,
    over: &Over,
    (wiring, followed): (&Wiring, &Mutex<Followed>),
) {
    let Some(listing) = crate::frontend_asks::project_listing(session) else {
        return;
    };
    let watching = v1::WatchApprovalsRequest {
        parent: listing.parent,
        root: listing.root,
        waiting: listing.waiting,
    };
    let mut ended: crate::frontend_asks_watch::Until<'_> = Box::pin(over.ended());
    let mut told = crate::frontend_asks::AsksTold::default();
    crate::frontend_asks_watch::tell_pushed(
        || async {
            let api = reach.serving().await.ok()??;
            Some(api.watch_approvals(watching.clone()).await)
        },
        &mut ended,
        reach.backoff(),
        |waiting| tell_news(&mut told, waiting, wiring, ring_bell),
        |notice| say_refused(followed, notice),
    )
    .await;
}

/// One list's outcome: each ask in `waiting` not told of yet is rung (the
/// bell, once) and recorded as told, then the look itself is recorded.
fn tell_news(
    told: &mut crate::frontend_asks::AsksTold,
    waiting: &[v1::Approval],
    wiring: &Wiring,
    mut ring: impl FnMut(),
) {
    for ask in told.news(waiting) {
        ring();
        record_ask(wiring, &format!("told {ask}"));
    }
    record_ask(wiring, "look");
}

/// Under `test-support`, a line of the frontend's watch for asks appended to
/// `<ctxloom home>/.ctxloom/test-frontend-asks` (`look` after each list the daemon pushed,
/// `told <ask>` after each ask rung), which the acceptance tests wait on.
/// Compiled out of the shipped binary.
#[cfg(feature = "test-support")]
fn record_ask(wiring: &Wiring, line: &str) {
    let path = wiring.home().join("test-frontend-asks");
    let mut held = wiring.fs().read_to_string(&path).unwrap_or_default();
    held.push_str(line);
    held.push('\n');
    let _ = wiring.fs().write_atomic(
        &path,
        held.as_bytes(),
        file_system::Perms::Exact(os::Mode::from_bits(0o600)),
    );
}

#[cfg(not(feature = "test-support"))]
fn record_ask(_wiring: &Wiring, _line: &str) {}

/// Which of two futures was ready first.
pub(crate) enum First<A, B> {
    Left(A),
    Right(B),
}

/// Poll `left` and `right` until one is ready; `right` is left as it was,
/// to be polled again.
pub(crate) async fn first<A, B>(
    mut left: Pin<Box<dyn Future<Output = A> + Send + '_>>,
    right: &mut Pin<Box<dyn Future<Output = B> + Send + '_>>,
) -> First<A, B> {
    std::future::poll_fn(|cx| {
        if let Poll::Ready(a) = left.as_mut().poll(cx) {
            return Poll::Ready(First::Left(a));
        }
        if let Poll::Ready(b) = right.as_mut().poll(cx) {
            return Poll::Ready(First::Right(b));
        }
        Poll::Pending
    })
    .await
}

/// Both futures, polled together, to their ends.
async fn both<A, B>(a: impl Future<Output = A>, b: impl Future<Output = B>) -> (A, B) {
    let (mut a, mut b) = (std::pin::pin!(a), std::pin::pin!(b));
    let (mut left, mut right) = (None, None);
    std::future::poll_fn(|cx| {
        if left.is_none() {
            if let Poll::Ready(value) = a.as_mut().poll(cx) {
                left = Some(value);
            }
        }
        if right.is_none() {
            if let Poll::Ready(value) = b.as_mut().poll(cx) {
                right = Some(value);
            }
        }
        match (left.take(), right.take()) {
            (Some(l), Some(r)) => Poll::Ready((l, r)),
            (l, r) => {
                left = l;
                right = r;
                Poll::Pending
            }
        }
    })
    .await
}

/// Under `test-support`, a terminal stood in (`CTXLOOM_TEST_TERMINAL`),
/// the launch the frontend was handed, written to
/// `<ctxloom home>/.ctxloom/test-frontend-launch.json`: the acceptance tests
/// compare the TUI's program, arguments, environment and directory with it.
/// Compiled out of the shipped binary.
#[cfg(feature = "test-support")]
fn record_launch(wiring: &Wiring, launch: &Launch) {
    if wiring.env().non_empty("CTXLOOM_TEST_TERMINAL").is_none() {
        return;
    }
    let record = serde_json::json!({
        "program": launch.program,
        "args": launch.args,
        "env": launch.env,
        "cwd": launch.cwd,
        "session_home": launch.session_home,
        "session_lock": launch.session_lock,
    });
    let path = wiring.home().join("test-frontend-launch.json");
    let _ = wiring.fs().write_atomic(
        &path,
        record.to_string().as_bytes(),
        file_system::Perms::Exact(os::Mode::from_bits(0o600)),
    );
}

#[cfg(test)]
#[path = "frontend.test.rs"]
mod tests;
