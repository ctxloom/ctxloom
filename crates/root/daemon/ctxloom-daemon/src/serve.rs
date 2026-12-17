//! `ctxloom daemon serve`: the user's daemon (D18), one per user, over the
//! ONE store that holds every project's streams (T14). Only the holder of
//! the single-instance lock serves (S-e: the one policy runner).
//!
//! This is composition alone (T18): the launcher is `daemon-application`'s
//! [`Daemon`], given its ports here (the engine registry, the child's plan by
//! its project's dry run, the hand-off files, the session directories, the
//! pump that hears each child, the run locks and the tokens). What stays
//! here is the root's: the single-instance lock, the runtime, the store and its core
//! (the read models registered in its kernel, S32), the listener and its
//! certificate, the discovery file, and the pace: the launcher's start
//! (the orphan sweep) first, then a round at the first commit through this
//! process's store handles (`CommitNotify`, the push) or after the poll
//! interval, whichever is first (another process's commit reaches no
//! in-process signal, so the poll stays, S-N4). The daemon exits when asked
//! (`daemon stop`), when another daemon's discovery replaced its own (it
//! lost the single-instance lock), or once it has hosted nothing, had nothing to do and
//! known no run started and not ended (M9: any process's) for its idle
//! time.

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::places::ProjectScratches;
use angzarr_embedded::angzarr_ports::CommitNotify;
use angzarr_embedded::angzarr_store_sqlite::SqliteStore;
use credentials::OsTokenSource;
use daemon_application::{
    ChildHomes, ChildPlans, Daemon, Ears, Folds, OneShots, Place as Told, Ports,
};
use file_system::Fs;
use hook_listener::{Beside, HookListener};
use run_ports::{ChildObservation, Discovery, SessionRecords, TokenSource};
use runs_application::UserGate;
use session_files::SessionDirs;

use super::files::{DaemonFiles, Instance, Unheld};
use super::snapshots::snapshots_for_this_build;
use crate::hosted_oneshots::HostedDistilling;
use crate::phases::Phases;
use crate::{heartbeat, probes, InProcessCore, Pace, Projectors};

/// How long a daemon starting waits for the single-instance lock.
const INSTANCE_WAIT: Duration = Duration::from_secs(5);

/// How long a daemon exiting waits for each one-shot it stopped to end:
/// the stop's grace (five seconds), and its end's recording.
const ONE_SHOT_END_WAIT: Duration = Duration::from_secs(10);

/// Where the daemon is: the ctxloom home, the temporary root, the
/// operating system's name, the user's own home (`Wiring::user_home`) and
/// the binary's full version stamp (M3).
pub(crate) struct Place {
    pub(crate) stamp: String,
    pub(crate) home: PathBuf,
    /// The single-instance lock's path (`instance_lock_path`).
    pub(crate) instance_lock: PathBuf,
    pub(crate) temp: PathBuf,
    pub(crate) os: String,
    pub(crate) user_home: Option<PathBuf>,
    /// The engines it hosts children on, composed as every launch's are
    /// (`commands::hosted_engines`).
    pub(crate) engines: Vec<daemon_application::HostedEngine>,
    /// The environment its children's checkouts' git runs in (s4-Q11).
    pub(crate) env: Arc<process_env::EnvSnapshot>,
}

/// The daemon's log, shared by the loop and the launcher.
type Say = Arc<Mutex<Box<dyn FnMut(&str) + Send>>>;

/// The daemon's log, as the API says into it.
struct DaemonSays(Say);

impl daemon_api::DaemonLog for DaemonSays {
    fn say(&self, line: &str) {
        said(&self.0, line);
    }
}

fn said(say: &Say, line: &str) {
    (say.lock().unwrap_or_else(PoisonError::into_inner))(line);
}

/// Why the daemon did not serve to its end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unserved {
    /// Another daemon held the single-instance lock for the whole of
    /// [`INSTANCE_WAIT`]: that one serves (or is starting, or stopping).
    Held { lock: String },
    /// It could not start, or its run failed: why.
    Failed(String),
    /// The home config does not read, which the daemon checks before it
    /// starts (owner, 2026-12-05): the failure to end with.
    Misconfigured(ctxloom_compose::LibError),
}

impl From<String> for Unserved {
    fn from(why: String) -> Unserved {
        Unserved::Failed(why)
    }
}

/// The instance lock, then the home config: one that does not read blocks
/// the start, as the supervisor's own check does (owner, 2026-12-05). After
/// the lock (a lost one still means "wait for the holder") and before
/// The daemon's files, under `instance_lock`; under test-support the kernel's clock is moved on
/// by what they hold in `test-clock-skew`.
fn daemon_files(fs: &Arc<dyn Fs>, home: &Path, instance_lock: PathBuf) -> DaemonFiles {
    let files = DaemonFiles::with_instance(Arc::clone(fs), home, instance_lock);
    #[cfg(feature = "test-support")]
    crate::core_link::skew_clock_by(&files);
    files
}

/// anything is opened or advertised.
fn admitted(fs: &Arc<dyn Fs>, files: &DaemonFiles, home: &Path) -> Result<Instance, Unserved> {
    let held = instance(files)?;
    ctxloom_compose::daemon::home_config(fs, home).map_err(|error| {
        Unserved::Misconfigured(ctxloom_compose::daemon::config_unreadable(
            home,
            coded_diagnostic::Report::of(&error),
        ))
    })?;
    Ok(held)
}

/// The single-instance lock, waited for within [`INSTANCE_WAIT`]; held by
/// another, the daemon declines ([`Unserved::Held`]). The server is the
/// process that opens the store, so it takes the lock BEFORE it does and
/// holds it for its whole life, whatever started it: a supervisor that dies
/// leaves the server serving under the lock, and a replacement server (a
/// newer build's) waits here for the old one to drain and let go.
fn instance(files: &DaemonFiles) -> Result<Instance, Unserved> {
    files
        .take_instance(INSTANCE_WAIT)
        .map_err(|unheld| match unheld {
            Unheld::Held { lock } => Unserved::Held { lock },
            Unheld::Failed {
                ext_err_txt: why, ..
            } => Unserved::Failed(format!("the single-instance lock cannot be taken: {why}")),
        })
}

/// Run the daemon in this process until it exits: the instance held, served,
/// advertised at bind, swept (not ready until then), then ticking. `say` is its log.
pub(crate) fn serve(
    fs: Arc<dyn Fs>,
    place: Place,
    pace: Pace,
    say: Box<dyn FnMut(&str) + Send>,
) -> Result<(), Unserved> {
    let Place {
        stamp,
        home,
        instance_lock,
        temp,
        os,
        user_home,
        engines,
        env,
    } = place;
    let home = home.as_path();
    let files = daemon_files(&fs, home, instance_lock);
    let held = admitted(&fs, &files, home)?;
    let say: Say = Arc::new(Mutex::new(say));
    // Watched from its own thread from the start, so a start-up or a loop
    // that is stuck does not outlive its test (test-support).
    let lifeline = Arc::new(Lifeline::of(&fs, &env));
    let _watch = lifeline.watching(&say);
    let runtime = super::runtime::build(super::runtime::workers()).map_err(|e| e.to_string())?;
    let phases = Phases::begin();
    // Boxed: the daemon's whole start and loop is this one future, and a
    // caller's thread (a test's) keeps it on its stack otherwise.
    let served = runtime.block_on(Box::pin(async move {
        let (core, kept) = opened_core(&fs, home, (&files, &stamp), (&say, &phases)).await?;
        // Under test-support, the kill switch at a step (U6), on every book
        // the core applies: the launcher's, its one-shots', its clients'.
        #[cfg(feature = "test-support")]
        dies_at_steps(&core.edge(), &files, &say);
        // What the loop shares with the API's use cases (slice 2 step 5). A
        // project's seal key is its own (owner ruling 2026-11-27): the one
        // ctxloom generated for it, or its trusted `.env`'s; one set each.
        sweeps_seal_key_temps(&fs, home, &say);
        let sealing = project_sealing(&fs, (&kept, &core.edge()), home);
        let (one_shots, distilling) = one_shots_over(
            &core,
            (home, &temp),
            &sealing,
            &checkout_loadouts(&kept),
            &say,
        );
        let shared = shared_over(&kept, (&fs, home), pace);
        let terminals = terminals_over(&core, home, &temp, &sealing, &checkout_loadouts(&kept));
        // Everything detached that holds the store: the exit ends it and waits.
        let holders = daemon_api::Holders::default();
        // Listening for SIGTERM BEFORE it advertises: a signal sent as the
        // advertisement is seen must not meet the default disposition.
        let terminated = hear_terminate(&fs, &shared, &say);
        let started = Box::pin(start(
            &fs,
            (home, &temp),
            &core,
            &kept,
            (os, user_home, stamp, pace, engines),
            (
                &files,
                &shared,
                &one_shots,
                &terminals,
                (&holders, &distilling),
            ),
            (&say, &env, &sealing, &phases),
        ))
        .await;
        let (listener, mut launcher, own) = match started {
            Ok(started) => started,
            Err(detail) => {
                let held = (shared, kept, one_shots, terminals, sealing);
                return start_failed(detail, (terminated, &holders, held), (core, &say)).await;
            }
        };
        let endpoint = own.endpoint.clone();
        said(&say, &format!("ready at {endpoint}"));
        let health = watching_health(&shared.heartbeat, &listener, (&files, pace), &say);
        let readiness = Readiness::of(&listener);
        held_at(&files, "serving", &say);
        let scheduler = scheduler_over(&core, &kept, (pace, &files), &say);
        // A SIGTERM is a drain (owner, 2026-11-15), a second one the plain
        // stop (`--even-if-live`); heard for the daemon's life.
        // The start-up is done: the loop's beat is judged by the round's bound.
        shared.loop_begins();
        let result = run(
            &mut launcher,
            &core,
            (&files, &own, &held),
            (pace, &shared, &terminals, lifeline.as_ref()),
            (&say, &readiness),
        )
        .await;
        // Whatever ended the loop (an idle exit, its home gone), it is not
        // ready from here on, before its liveness goes with its listener.
        shared.begin_leaving(true, &readiness).await;
        stop_watching_health(health);
        lifelong_ended(terminated, scheduler, &say).await;
        files.withdraw_own(&own);
        // The advertisement is gone and the instance lock still held.
        held_at(&files, "withdrawn", &say);
        // Every holder of the store let go before the close (ruling 131):
        // the launcher (its edge and its folds), the edge, the listener's
        // connection and stream tasks (its stop returns once every copy of
        // its service is released), and the read models kept here, each of
        // which holds the store through its gap fill (`StoreFill`) for as
        // long as any copy of it lives; the kernel's copies go with the
        // core.
        launcher.end_all().await;
        // The one-shots it hosts were asked to stop with its children: each
        // thread is waited for, so its run's end is recorded and its copy of
        // the core let go before the store closes.
        if !joined(one_shots.take_threads(), ONE_SHOT_END_WAIT) {
            said(
                &say,
                "a one-shot did not end in time: its run is left to the next sweep",
            );
        }
        drop(launcher);
        let _ = listener.stop().await;
        holders_ended(&holders, &say).await;
        drop(shared);
        drop(kept);
        drop(one_shots);
        // A session a frontend still runs keeps its thread (and its copy of
        // the core) until its frontend reports: the store's close then says
        // so, and the frontend reports to the next daemon (S17).
        drop(terminals);
        // The seal keys read the read models, which hold the store.
        drop(sealing);
        said(&say, "exited");
        // Closed, not dropped (ruling 131).
        store_closed(core.close().await, (&fs, home), &say).await;
        result
    }));
    // Its runtime let go within a bound, never waited on for good: a live
    // frontend's session keeps a blocking task (its `WatchRun`, waiting on
    // the session's thread, which waits on the frontend) that a plain drop
    // waits out for the frontend's life, and every SIGTERM meanwhile is
    // taken by the runtime's handler and heard by nothing (2026-11-15: a
    // test's daemon outlived its home 43 minutes; ruling 114). What is left
    // ends with the process.
    runtime.shutdown_timeout(RUNTIME_END);
    served.map_err(Unserved::Failed)
}

/// The store opened and its snapshots held to this build, then the core
/// started over it with the read models registered in its kernel (S32), so a
/// SIMPLE request waits for them; the launcher catches the same folds up for
/// what other processes commit. Each is said with how long it took.
async fn opened_core(
    fs: &Arc<dyn Fs>,
    home: &Path,
    (files, stamp): (&DaemonFiles, &str),
    (say, phases): (&Say, &Phases),
) -> Result<(InProcessCore<SqliteStore>, Projectors), String> {
    let store = opened_for_this_build(fs, home, (files, stamp), say).await?;
    said(say, &phases.lap("the store's open and snapshot purge"));
    // The holds an earlier build kept, naming types this one does not know, before anything is
    // served.
    set_aside_unknown_holds(fs, home, say);
    let mut kept = Projectors::default();
    let mut unkept = Vec::new();
    let projections = home.join("projections");
    let core = InProcessCore::start_with(store, |store| {
        (kept, unkept) = Projectors::stored(store, fs.as_ref(), &projections);
        kept.clone()
    })
    .await;
    for line in &unkept {
        said(say, line);
    }
    said(
        say,
        &phases.lap("the core's start (read models registered)"),
    );
    says_failed_projectors(&core.edge(), say);
    Ok((core, kept))
}

#[expect(clippy::disallowed_methods, reason = "the daemon is the one writer")]
/// The store, opened to write. A snapshot an earlier build wrote is a fold
/// this one may not make: they are purged once per build
/// ([`snapshots_for_this_build`]), said when they were. A purge that fails
/// closes the store (ruling 131: closed, not dropped) and fails the start.
async fn opened_for_this_build(
    fs: &Arc<dyn Fs>,
    home: &Path,
    (files, stamp): (&DaemonFiles, &str),
    say: &Say,
) -> Result<SqliteStore, String> {
    let store = ctxloom_store_sqlite::Stores::new(Arc::clone(fs), home)
        .open()
        .await
        .map_err(|e| coded_diagnostic::Diagnostic::code(&e).to_string())?;
    match snapshots_for_this_build(&store, files, stamp).await {
        Ok(Some(removed)) => {
            said(
                say,
                &format!("snapshots purged for build {stamp}: {removed} removed"),
            );
            Ok(store)
        }
        Ok(None) => Ok(store),
        Err(failed) => {
            let _ = store.close().await;
            said(say, &format!("the start failed: {failed}"));
            Err(failed.to_string())
        }
    }
}

/// How long the daemon waits, once its store is closed, for the last
/// connection to the file to close and take the log away
/// ([`ctxloom_store_sqlite::Stores::at_rest`]); it ends the moment the log is gone.
const STORE_REST: Duration = Duration::from_secs(5);

/// What the close of the store came to, said; and once it closed, the
/// process does not go before the file is at rest: the last close of it may
/// be a read's connection, closing on a thread of its own, and a process
/// that exits first leaves the write-ahead log behind.
async fn store_closed(
    closed: Result<(), super::core_link::Unclosed>,
    (fs, home): (&Arc<dyn Fs>, &Path),
    say: &Say,
) {
    match closed {
        Ok(()) => {
            let stores = ctxloom_store_sqlite::Stores::new(Arc::clone(fs), home);
            if !stores.at_rest(STORE_REST) {
                said(say, "the store's write-ahead log was left behind");
                said(
                    say,
                    "the store's write-ahead log: the close itself reported no error",
                );
                for line in stores.why_not_at_rest().await {
                    said(say, &format!("the store's write-ahead log: {line}"));
                }
            }
        }
        Err(unclosed) => said(say, &format!("the store did not close: {unclosed}")),
    }
}

/// The daemon API's readiness: the health service named by the generated
/// service's own constant (`ctxloom.v1.Ctxloom`), beside liveness (`""`).
/// NOT_SERVING from bind until the start-up is done, SERVING after, and
/// NOT_SERVING again from the moment the daemon takes a plain stop, starts a
/// drain (owner, 2026-12-04), or the loop ends (its idle exit), so a client
/// always reads NOT_SERVING as "wait and try again": a daemon that then exits
/// is seen as gone and the client that waited on it starts the next one,
/// whether or not it spawned the one it found (owner, 2026-12-03: one
/// readiness signal, no separate "leaving"). A draining daemon keeps the
/// connections its frontends already hold: see `run` and `begin_leaving`.
#[derive(Clone)]
struct Readiness(Arc<dyn Fn(hook_listener::ServingStatus) -> ReportFuture + Send + Sync>);

/// What a [`Readiness`] report returns.
type ReportFuture = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;

impl Readiness {
    /// The readiness of `listener`'s health service.
    fn of(listener: &HookListener) -> Readiness {
        let health = listener.health();
        Readiness::reporting(move |status| {
            let health = health.clone();
            Box::pin(async move {
                health
                    .set_service_status(daemon_proto::service::ctxloom_server::SERVICE_NAME, status)
                    .await;
                health
                    .set_service_status(
                        daemon_proto::service::v2::ctxloom_service_server::SERVICE_NAME,
                        status,
                    )
                    .await;
            })
        })
    }

    /// A readiness that tells `report` each status (the loop driven without a
    /// listener, by a test, records them).
    fn reporting(
        report: impl Fn(hook_listener::ServingStatus) -> ReportFuture + Send + Sync + 'static,
    ) -> Readiness {
        Readiness(Arc::new(report))
    }

    /// The readiness of `listener`, registered NOT_SERVING: made the moment
    /// it is bound, before the discovery file names it, so no client finds
    /// it unregistered.
    async fn registered_on(listener: &HookListener) -> Readiness {
        let readiness = Readiness::of(listener);
        readiness.warming().await;
        readiness
    }

    async fn warming(&self) {
        (self.0)(hook_listener::ServingStatus::NotServing).await;
    }

    async fn ready(&self) {
        (self.0)(hook_listener::ServingStatus::Serving).await;
    }

    async fn leaving(&self) {
        (self.0)(hook_listener::ServingStatus::NotServing).await;
    }
}

/// `grpc.health.v1` says SERVING only while the loop makes progress, by its
/// beat or by its thread's CPU time (heartbeat.rs): judged on a thread of its
/// own, so a loop that is busy for minutes, or a runtime that is starved,
/// cannot stop the judging.
///
/// Called on the loop's own thread (the `block_on` of the daemon's runtime),
/// for that is the thread whose CPU time is read.
fn watching_health(
    heartbeat: &Arc<heartbeat::Heartbeat>,
    listener: &HookListener,
    (files, pace): (&DaemonFiles, Pace),
    say: &Say,
) -> Option<heartbeat::HealthThread> {
    let bound = stale_bound(files, pace);
    let health = listener.health();
    let runtime = tokio::runtime::Handle::current();
    let note = {
        let say = Arc::clone(say);
        move |line: &str| said(&say, line)
    };
    // The loop thread's clock; a host that will not give it leaves the
    // judgement to the beat alone, said in the log.
    let cpu = match thread_cpu::this_thread_cpu() {
        Ok(cpu) => Some(cpu),
        Err(why) => {
            said(
                say,
                &format!(
                    "the loop thread's CPU time cannot be read ({why}): health is judged by the beat alone"
                ),
            );
            None
        }
    };
    let mut holds = crate::hold_watch::HoldWatch::default();
    let started = heartbeat::spawn_with(
        Arc::clone(heartbeat),
        cpu,
        heartbeat::Timing::of(bound),
        // The publish blocks THIS thread on the status write, not a runtime
        // worker: `Handle::block_on` polls the future on the caller, and the
        // health service's status is a lock and a watch send that need no
        // worker to complete.
        move |status| runtime.block_on(health.set_service_status("", status)),
        note,
        move |say| {
            holds.look(held_projection::holding::live(), Instant::now(), say);
        },
    );
    match started {
        Ok(thread) => Some(thread),
        Err(why) => {
            said(say, &format!("the health thread did not start: {why}"));
            None
        }
    }
}

/// Stopped before the listener's shutdown sets NOT_SERVING, so a late look
/// cannot set it back.
fn stop_watching_health(watch: Option<heartbeat::HealthThread>) {
    if let Some(watch) = watch {
        watch.stop();
    }
}

/// How old the loop's beat may grow before liveness is NOT_SERVING: the
/// heartbeat's bound over the daemon's poll; under test-support, the
/// switch's while it is there.
#[cfg(feature = "test-support")]
fn stale_bound(files: &DaemonFiles, pace: Pace) -> Duration {
    files
        .stale_after_override()
        .unwrap_or_else(|| heartbeat::stale_after(pace.poll))
}

#[cfg(not(feature = "test-support"))]
fn stale_bound(_: &DaemonFiles, pace: Pace) -> Duration {
    heartbeat::stale_after(pace.poll)
}

/// How long the daemon's exit waits for its runtime's blocking tasks.
const RUNTIME_END: Duration = Duration::from_secs(5);

/// How long the daemon's exit waits for its scheduler's tick to finish.
const SCHEDULER_END: Duration = Duration::from_secs(5);

/// The scheduler (step 8 U5a), for the daemon's life, over `core` and the
/// due model `kept` registered in its kernel, on the system clock, looking
/// at the store at the daemon's poll; its lines in the daemon's log. Its
/// alarms fire while the daemon drains too.
fn scheduler_over(
    core: &InProcessCore<SqliteStore>,
    kept: &Projectors,
    (pace, files): (Pace, &DaemonFiles),
    say: &Say,
) -> crate::scheduling::Scheduler {
    let say = Arc::clone(say);
    crate::scheduling::start(
        core.share(),
        kept.due.clone().unwrap_or_default(),
        scheduler_clock(files),
        pace.poll,
        Arc::new(move |line: &str| said(&say, line)),
    )
}

/// The scheduler's clock: the system's; under test-support, held while
/// the daemon's `test-hold-alarms` is there ([`DaemonFiles::alarms_held`]).
#[cfg(feature = "test-support")]
fn scheduler_clock(files: &DaemonFiles) -> Arc<dyn scheduler_ports::Clock> {
    Arc::new(HeldAlarms {
        files: files.clone(),
    })
}

/// The shipped scheduler's clock is the system's.
#[cfg(not(feature = "test-support"))]
fn scheduler_clock(_: &DaemonFiles) -> Arc<dyn scheduler_ports::Clock> {
    Arc::new(crate::SystemClock)
}

/// The system's clock, standing at the instant a hold of the alarms names
/// while it lasts (test-support).
#[cfg(feature = "test-support")]
struct HeldAlarms {
    files: DaemonFiles,
}

#[cfg(feature = "test-support")]
impl scheduler_ports::Clock for HeldAlarms {
    fn now(&self) -> angzarr_embedded::Timestamp {
        match self.files.alarms_held_at() {
            Some(seconds) => angzarr_embedded::Timestamp { seconds, nanos: 0 },
            None => scheduler_ports::Clock::now(&crate::SystemClock),
        }
    }
}

/// The SIGTERM listener cut and JOINED: an aborted task is dropped later by
/// its worker, and what it holds (the read models, so the store) must be let
/// go before the store closes.
async fn cut(terminated: Option<tokio::task::JoinHandle<()>>) {
    if let Some(terminated) = terminated {
        terminated.abort();
        let _ = terminated.await;
    }
}

/// What runs for the daemon's life, ended once its loop returns and before
/// anything else is let go: the SIGTERM listener, then the scheduler, whose
/// copy of the core goes before the store closes (ruling 131). A scheduler
/// that does not end in time is cut, and said.
async fn lifelong_ended(
    terminated: Option<tokio::task::JoinHandle<()>>,
    scheduler: crate::scheduling::Scheduler,
    say: &Say,
) {
    cut(terminated).await;
    if !scheduler.stop(SCHEDULER_END).await {
        said(say, "the scheduler did not stop in time: it was cut");
    }
}

/// Whether every thread of `threads` finished within `within` (each joined
/// as it does); the ones that did not are left running.
fn joined(threads: Vec<std::thread::JoinHandle<()>>, within: Duration) -> bool {
    let until = Instant::now() + within;
    let mut all = true;
    for thread in threads {
        while !thread.is_finished() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        match thread.is_finished() {
            true => {
                let _ = thread.join();
            }
            false => all = false,
        }
    }
    all
}

/// What the loop shares with its API, its drain's period read from
/// `pace`'s default and `home`'s config.
fn shared_over(kept: &Projectors, (fs, home): (&Arc<dyn Fs>, &Path), pace: Pace) -> Arc<Shared> {
    Arc::new(
        Shared::new(
            kept.index.clone().unwrap_or_default(),
            kept.board.clone().unwrap_or_default(),
            Period {
                default: pace.hand_over,
                configured: configured_drain_timeout(fs, home),
            },
        )
        .watching(DaemonFiles::new(Arc::clone(fs), home))
        .looking_behind(kept.behindness()),
    )
}

/// The daemon's monotonic clock (OD-54): the time since its process made it;
/// under test-support, ahead by what the `test-clock-skew` file holds
/// ([`DaemonFiles::clock_skew`]), so a test makes a lease's time pass without
/// waiting. The shipped build reads no such file.
struct ProcessClock {
    began: Instant,
    #[cfg(feature = "test-support")]
    files: DaemonFiles,
}

impl ProcessClock {
    fn new(files: &DaemonFiles) -> ProcessClock {
        #[cfg(not(feature = "test-support"))]
        let _ = files;
        ProcessClock {
            began: Instant::now(),
            #[cfg(feature = "test-support")]
            files: files.clone(),
        }
    }
}

impl daemon_application::Monotonic for ProcessClock {
    fn now(&self) -> Duration {
        let elapsed = self.began.elapsed();
        #[cfg(feature = "test-support")]
        let elapsed = elapsed + self.files.clock_skew();
        elapsed
    }
}

/// The home config's `daemon.drain_timeout` (owner, 2026-11-15), read
/// afresh each time it is asked ([`super::drain::configured_drain_timeout`]).
fn configured_drain_timeout(fs: &Arc<dyn Fs>, home: &Path) -> Reader {
    let (fs, home) = (Arc::clone(fs), home.to_path_buf());
    Box::new(move || super::drain::configured_drain_timeout(&fs, &home))
}

/// Whether the daemon is to ignore a stop and a drain: only under
/// test-support, while its switch is there.
#[cfg(feature = "test-support")]
fn deaf_to_stop(files: &DaemonFiles) -> bool {
    files.deaf_to_stop()
}

#[cfg(not(feature = "test-support"))]
fn deaf_to_stop(_: &DaemonFiles) -> bool {
    false
}

/// Whether the test-support switch that wedges the loop (`test-wedge-loop`)
/// is there.
#[cfg(feature = "test-support")]
fn wedge_loop(files: &DaemonFiles) -> bool {
    files.wedge_loop()
}

#[cfg(not(feature = "test-support"))]
fn wedge_loop(_: &DaemonFiles) -> bool {
    false
}

/// Under test-support, the lifeline to the test that started the daemon
/// (`CTXLOOM_TEST_LIFELINE`, `run_ports::LIFELINE_VARIABLE`): a lock file the
/// test process holds for its life. Once the daemon can take that lock
/// (the kernel lets it go however the test ended, SIGKILL included, and a
/// pid reused names no lock) its test is gone. A plain build has none.
struct Lifeline {
    fs: Arc<dyn Fs>,
    path: Option<PathBuf>,
}

impl Lifeline {
    #[cfg(feature = "test-support")]
    fn of(fs: &Arc<dyn Fs>, env: &process_env::EnvSnapshot) -> Lifeline {
        Lifeline {
            fs: Arc::clone(fs),
            path: env
                .non_empty(run_ports::LIFELINE_VARIABLE)
                .map(PathBuf::from),
        }
    }

    #[cfg(not(feature = "test-support"))]
    fn of(fs: &Arc<dyn Fs>, _: &process_env::EnvSnapshot) -> Lifeline {
        Lifeline {
            fs: Arc::clone(fs),
            path: None,
        }
    }

    /// Whether the test that started it is gone ([`files::lifeline_cut`]).
    fn cut(&self) -> bool {
        let Some(path) = self.path.as_deref() else {
            return false;
        };
        super::files::lifeline_cut(&*self.fs, path)
    }

    /// Watch the lifeline from a thread of its own, which no round of the
    /// loop drives: a loop stuck in a deadlock runs no round, so a daemon
    /// whose test is gone would live for ever. Once the lifeline is cut the
    /// loop is given [`LIFELINE_GRACE`] to end the daemon itself (it ends
    /// what it hosts first); then `exit` is called. The watch ends when the
    /// returned guard is dropped. Under test-support only: a plain build
    /// reads no lifeline.
    #[cfg(feature = "test-support")]
    fn watching(self: &Arc<Lifeline>, say: &Say) -> Watch {
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        if self.path.is_some() {
            let (lifeline, flag, say) = (Arc::clone(self), Arc::clone(&stop), Arc::clone(say));
            let spawned = std::thread::Builder::new()
                .name("ctxloom-lifeline".to_string())
                .spawn(move || {
                    lifeline.watch(&flag, (LIFELINE_LOOK, LIFELINE_GRACE), || {
                        // The log's lock may be the stuck loop's: say it if
                        // it is free, exit either way.
                        if let Ok(mut log) = say.try_lock() {
                            log("its test is gone and the loop did not end the daemon: exiting");
                        }
                        std::process::exit(LIFELINE_EXIT);
                    });
                });
            drop(spawned);
        }
        Watch { stop }
    }

    /// The watch's body: look every `look` until the lifeline is cut, give
    /// the loop `grace` to end the daemon, then `exit`; `stop` ends it.
    #[cfg(feature = "test-support")]
    fn watch(
        &self,
        stop: &std::sync::atomic::AtomicBool,
        (look, grace): (Duration, Duration),
        exit: impl FnOnce(),
    ) {
        use std::sync::atomic::Ordering::Relaxed;
        while !self.cut() {
            if stop.load(Relaxed) {
                return;
            }
            std::thread::sleep(look);
        }
        let until = Instant::now() + grace;
        while Instant::now() < until {
            if stop.load(Relaxed) {
                return;
            }
            std::thread::sleep(look);
        }
        if !stop.load(Relaxed) {
            exit();
        }
    }

    #[cfg(not(feature = "test-support"))]
    fn watching(self: &Arc<Lifeline>, _: &Say) -> Watch {
        Watch {}
    }
}

/// A lifeline's watch, ended when it is dropped.
struct Watch {
    #[cfg(feature = "test-support")]
    stop: Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(feature = "test-support")]
impl Drop for Watch {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// How often the lifeline's watch looks at it.
#[cfg(feature = "test-support")]
const LIFELINE_LOOK: Duration = Duration::from_millis(500);

/// How long the loop is given to end a daemon whose lifeline is cut before
/// the watch ends the process.
#[cfg(feature = "test-support")]
const LIFELINE_GRACE: Duration = Duration::from_secs(10);

/// The status of a daemon its lifeline's watch ended (a failure, 32).
#[cfg(feature = "test-support")]
const LIFELINE_EXIT: i32 = 32;

/// Hear SIGTERM for the daemon's life (owner, 2026-11-15): the first asks
/// it to drain within its configured timeout, as
/// `daemon stop --drain` does; a second is the plain stop, ending what it
/// hosts (`--even-if-live`, ruling 114's stop of each engine). None heard
/// when the platform cannot listen (said in the log).
///
/// The drain's loop, not this task, tells the live frontends when they
/// will be stopped and asks them to stop then: both are commands on their
/// runs' streams (`NotifyHolder`, `RequestStop`), sent through the daemon's
/// own edge.
fn hear_terminate(
    fs: &Arc<dyn Fs>,
    shared: &Arc<Shared>,
    say: &Say,
) -> Option<tokio::task::JoinHandle<()>> {
    let mut signals = match fs.os().signals(&[os::Signal::Terminate]) {
        Ok(signals) => signals,
        Err(e) => {
            said(
                say,
                &format!("cannot listen for SIGTERM ({e}): a SIGTERM ends the daemon"),
            );
            return None;
        }
    };
    let (shared, say) = (Arc::clone(shared), Arc::clone(say));
    Some(tokio::spawn(async move {
        let _ = signals.recv().await;
        said(&say, "SIGTERM: asked to drain");
        // Draining and stopping take the round's lock: on the blocking side,
        // never on this async worker.
        let asked = Arc::clone(&shared);
        let _ = held_projection::blocking_side::spawn_blocking(move || {
            daemon_api::Hosting::drain(asked.as_ref(), None);
        })
        .await;
        shared.wake.notify_one();
        let _ = signals.recv().await;
        said(&say, "SIGTERM again: asked to stop even if live");
        let asked = Arc::clone(&shared);
        let _ = held_projection::blocking_side::spawn_blocking(move || {
            daemon_api::Hosting::stop(asked.as_ref(), true);
        })
        .await;
        shared.wake.notify_one();
    }))
}

/// What the daemon says of itself, fixed at its start (`started_at` its
/// seconds since the epoch).
fn about(stamp: &str, started_at: i64, pace: Pace) -> daemon_api::About {
    daemon_api::About {
        pid: std::process::id(),
        version: stamp.to_string(),
        start_time: angzarr_embedded::Timestamp {
            seconds: started_at,
            nanos: 0,
        },
        idle_limit_seconds: pace.idle.as_secs(),
    }
}

/// The launcher, its drain's period `pace.hand_over` timed by this process's
/// clock (OD-54).
fn timed<E: run_ports::Edge + 'static>(
    launcher: Daemon<E>,
    (pace, files): (Pace, &DaemonFiles),
) -> Daemon<E> {
    launcher
        .clocked(Arc::new(ProcessClock::new(files)))
        .handing_over_within(pace.hand_over)
}

/// The clock a kept trash slot's age is told by (G12): now; under
/// test-support, moved on by the span the daemon's own environment names in
/// `CTXLOOM_TEST_CLOCK_OFFSET` (the harness stops the daemon and starts the
/// next with the offset). A value that is no span refuses the start.
fn trash_clock(env: &process_env::EnvSnapshot) -> Result<library_station::Clock, String> {
    let offset = super::clock_offset(env)
        .map_err(|cause| format!("CTXLOOM_TEST_CLOCK_OFFSET: {cause}"))?
        .as_secs()
        .try_into()
        .unwrap_or(i64::MAX);
    Ok(Arc::new(move || seconds_now().saturating_add(offset)))
}

fn seconds_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

/// The one-shots the daemon hosts (U4), each over `core` shared, on the
/// daemon's runtime (the one this is called on): the API creates and
/// watches them, the launcher stops them.
fn one_shots_over(
    core: &InProcessCore<SqliteStore>,
    (home, temp): (&Path, &Path),
    sealing: &Arc<dyn run_ports::Sealing>,
    loadouts: &Arc<dyn run_application::LoadoutSource>,
    say: &Say,
) -> (Arc<daemon_application::OneShots>, HostedDistilling) {
    let distilling = HostedDistilling::new({
        let say = Arc::clone(say);
        Arc::new(move |line: &str| said(&say, line))
    });
    let runtime = tokio::runtime::Handle::current();
    let log = Arc::new(daemon_api::StreamRunLog::new(
        core.edge(),
        core.store_handle(),
    ));
    let shots = Arc::new(daemon_application::OneShots::new(Box::new(
        crate::hosted_oneshots::HostedOneShots {
            core: core.share(),
            runtime,
            home: home.to_path_buf(),
            temp: temp.to_path_buf(),
            sealing: Arc::clone(sealing),
            log,
            loadouts: Arc::clone(loadouts),
            distilling: distilling.clone(),
        },
    )));
    (shots, distilling)
}

impl HostedDistilling {
    /// INTERIM (owner ruling Q2: the runner client writes the file): a distill
    /// run's answer is written host-side, by the effect that hosts the run,
    /// through the daemon's own API.
    fn write_through(
        &self,
        calls: &Arc<dyn daemon_api::Calls>,
        say: &Say,
    ) -> Arc<dyn daemon_application::Distilling> {
        let writes: Arc<dyn daemon_application::Distilling> = Arc::new(DistillWrites {
            calls: Arc::clone(calls),
            say: Arc::clone(say),
        });
        self.set(&writes);
        writes
    }
}

/// What a daemon's start shares with its loop and its API: its files, the
/// round's state, the one-shots it hosts and the sessions it prepares.
type Hosts<'a> = (
    &'a DaemonFiles,
    &'a Arc<Shared>,
    &'a Arc<OneShots>,
    &'a Arc<daemon_application::Terminals>,
    (&'a daemon_api::Holders, &'a HostedDistilling),
);

/// The interactive sessions the daemon prepares (U5), each over `core`
/// shared, on the daemon's runtime: the API creates and watches them.
fn terminals_over(
    core: &InProcessCore<SqliteStore>,
    home: &Path,
    temp: &Path,
    sealing: &Arc<dyn run_ports::Sealing>,
    loadouts: &Arc<dyn run_application::LoadoutSource>,
) -> Arc<daemon_application::Terminals> {
    let runtime = tokio::runtime::Handle::current();
    Arc::new(
        daemon_application::Terminals::new(
            Box::new(crate::hosted_terminals::HostedTerminals {
                core: core.share(),
                runtime: runtime.clone(),
                home: home.to_path_buf(),
                temp: temp.to_path_buf(),
                sealing: Arc::clone(sealing),
                loadouts: Arc::clone(loadouts),
            }),
            Arc::new(crate::run_record::EdgeRunRecord {
                edge: core.edge(),
                runtime: runtime.clone(),
            }),
        )
        // Each terminal run's client is given its bootstrap bearer, to attach to
        // the runner service and be fed what its run owes it.
        .with_credentials(Arc::new(crate::run_record::EdgeCredentials {
            edge: core.edge(),
            tokens: Arc::new(OsTokenSource),
            runtime,
        })),
    )
}

/// The link to the broker its supervisor runs: read once, at the daemon's
/// start, and held for the daemon's life by the API that says it. None with
/// the switch off or no record, and the daemon is as it was.
async fn broker_link(
    fs: &Arc<dyn Fs>,
    home: &Path,
    files: &DaemonFiles,
) -> Option<Arc<dyn daemon_api::BrokerLinks>> {
    let on = ctxloom_compose::daemon::home_config(fs, home).is_ok_and(|config| config.broker_on());
    crate::broker_link::connect(files, on)
        .await
        .map(|link| link as Arc<dyn daemon_api::BrokerLinks>)
}

/// The daemon started (its bearer and certificate minted, its listener
/// serving the coordinator and the `Ctxloom` service, the launcher
/// composed, the discovery file published): the listener, the launcher and
/// its own advertisement. On a failure what it started is let go (the
/// listener stopped) before it answers, so its caller can close the store.
/// The run record the liveness readers ask: the board the daemon folds.
fn liveness_record(kept: &Projectors) -> Arc<daemon_board::Boards> {
    Arc::new(kept.board.clone().unwrap_or_default())
}

async fn start(
    fs: &Arc<dyn Fs>,
    (home, temp): (&Path, &Path),
    core: &InProcessCore<SqliteStore>,
    kept: &Projectors,
    (os, user_home, stamp, pace, engines): (
        String,
        Option<PathBuf>,
        String,
        Pace,
        Vec<daemon_application::HostedEngine>,
    ),
    (files, shared, one_shots, terminals, (holders, hosted_distilling)): Hosts<'_>,
    (say, env, sealing, phases): (
        &Say,
        &Arc<process_env::EnvSnapshot>,
        &Arc<dyn run_ports::Sealing>,
        &Phases,
    ),
) -> Result<(HookListener, Daemon<CoreEdge>, Discovery), String> {
    let edge = core.edge();
    // The user bearer (T12): minted at each start, advertised in the
    // discovery file alone.
    let bearer = OsTokenSource.mint();
    let identity = said_identity(fs.as_ref(), home, say)?;
    // The sessions their ctxloom MCP server watches (the terminal wake):
    // the API's `WatchSession` watches, the loop publishes each round.
    let watches = daemon_application::WatchPace::new(daemon_application::KEEPALIVE);
    // Which holders are alive: the streams they hold open (a frontend's
    // `WatchRun`, a runner's `Attach`) keep it, and the loop ends the run of
    // one whose stream has been gone for its lease's time. It is the loop's
    // own state, kept in memory and never recorded.
    let clock = Arc::new(ProcessClock::new(files));
    let liveness = Arc::new(daemon_application::Liveness::new(clock));
    let api = daemon_api::Api::new(daemon_api::Parts {
        edge: Arc::clone(&edge),
        index: kept.index.clone().unwrap_or_default(),
        pending: kept.pending.clone().unwrap_or_default(),
        board: kept.board.clone().unwrap_or_default(),
        commits: core.store_handle(),
        hosting: Arc::clone(shared) as Arc<dyn daemon_api::Hosting>,
        states: Arc::new(Locks::new(fs, home, liveness_record(kept))),
        harps: Arc::new(FreshHarps),
        about: about(&stamp, seconds_now(), pace),
        broker: broker_link(fs, home, files).await,
    })
    // The one-shots it hosts (U4).
    .hosting_one_shots(Arc::clone(one_shots))
    // A live session's re-assembled context is handed through its
    // engine (step 10c U13).
    .delivering(Arc::new(EngineDeliveries::of(&engines)))
    .watching(watches)
    .holding(holders.clone())
    .tracking(Arc::clone(&liveness))
    // Each older session's MCP server it admits, said in its log.
    .logging(Arc::new(DaemonSays(Arc::clone(say))))
    .running_containers(super::container_work::workers(home, temp, env))
    // `session worktrees`, in every build (a listing removes nothing).
    .scratching(ProjectScratches::at(
        (fs, home, temp),
        liveness_record(kept),
    ));
    #[cfg(feature = "purge")]
    let api = api.destroying(
        super::places::ProjectPlaces::at((fs, home, temp), liveness_record(kept)),
        Arc::new(super::places::StorePurges(core.share())),
    );
    // Before anything is served, so no session of this daemon starts
    // meanwhile: each split project's directories moved to its one id.
    move_split_projects(fs, home, env, (core, kept), &api, say).await;
    let calls = served(
        api,
        (fs, files, trash_clock(env)?, env),
        (home, temp, &stamp, core.store_handle()),
        (&engines, terminals, kept, sealing),
    );
    let distilling = hosted_distilling.write_through(&calls, say);
    let runners = crate::runner_hosting::Runners::switched(env, &edge, kept, &liveness);
    let listener = listening(
        &edge,
        files,
        (&calls, holders, kept),
        (
            (&bearer, &identity, Some(&runners)),
            child_outputs(home, temp, kept),
        ),
        say,
    )
    .await?;
    said(say, &phases.lap("the listener bound"));
    let readiness = Readiness::registered_on(&listener).await;
    let (listener, endpoint) = endpoint_of(listener).await?;
    // The one port the daemon listens on: no container is given a forward to it.
    let daemon_port = listener.local_addr().port();
    shared.serving_at(&endpoint);
    let launcher = launcher(
        fs,
        (home, temp),
        &edge,
        kept,
        (engines, user_home.clone(), env),
        (
            told(home, os, user_home),
            sealing,
            shared.wake(),
            daemon_port,
        ),
        (Arc::clone(say), holders.clone(), core.store_handle()),
    )
    .hosting_one_shots(Arc::clone(one_shots))
    .keeping_liveness(liveness)
    .distilling(distilling)
    .titling(Arc::new(TitleHostings {
        calls: Arc::clone(&calls),
    }))
    .dated(Arc::new(SystemClock));
    let launcher = under_runners(
        launcher,
        Some(runners).filter(crate::runner_hosting::Runners::hosting),
        (fs, files, env),
        (&*endpoint, &identity),
    );
    let launcher = timed(launcher, (pace, files))
        // OD-59 (2), the ONE named exception to "the daemon never reads a
        // hold": its start delivers a judged run's session's hold first.
        .flushing_at_start(start_flush(fs, home, &edge, &stamp));
    let own = discovery(stamp, endpoint, &identity, bearer, home);
    advertised_or_stopped(
        listener,
        launcher,
        core,
        (files, shared.as_ref()),
        (own, &readiness),
        (say, phases),
    )
    .await
}

/// What the daemon advertises in its discovery file: its build, process,
/// endpoint, certificate, bearer and data directory.
fn discovery(
    stamp: String,
    endpoint: String,
    identity: &local_record::TlsIdentity,
    bearer: run_ports::Token,
    home: &Path,
) -> Discovery {
    Discovery {
        stamp,
        pid: std::process::id(),
        endpoint,
        cert: identity.public().clone(),
        bearer,
        home: home.display().to_string(),
    }
}

/// The daemon advertised and swept, with its listener; on a failure the
/// listener is stopped before the failure is answered.
async fn advertised_or_stopped(
    listener: HookListener,
    launcher: Daemon<CoreEdge>,
    core: &InProcessCore<SqliteStore>,
    (files, shared): (&DaemonFiles, &Shared),
    (own, readiness): (Discovery, &Readiness),
    (say, phases): (&Say, &Phases),
) -> Result<(HookListener, Daemon<CoreEdge>, Discovery), String> {
    match advertised_and_swept(
        launcher,
        core,
        (files, shared),
        (&own, readiness),
        (say, phases),
    )
    .await
    {
        Ok(launcher) => Ok((listener, launcher, own)),
        Err(detail) => {
            let _ = listener.stop().await;
            Err(detail)
        }
    }
}

/// A start that fails before it serves closes its store as every exit does
/// (ruling 131): what holds it (`held`, the listener's signal task and the
/// holders) is let go first, then the store is closed, and the start's failure
/// is answered.
async fn start_failed<H, R>(
    detail: String,
    (terminated, holders, held): (Option<tokio::task::JoinHandle<()>>, &daemon_api::Holders, H),
    (core, say): (InProcessCore<SqliteStore>, &Say),
) -> Result<R, String> {
    cut(terminated).await;
    holders_ended(holders, say).await;
    drop(held);
    said(say, &format!("the start failed: {detail}"));
    match core.close().await {
        Ok(()) => said(say, "the store is closed"),
        Err(unclosed) => said(say, &format!("the store did not close: {unclosed}")),
    }
    Err(detail)
}

/// What each run's loadout reads its files from: the library checkouts the
/// daemon keeps.
fn checkout_loadouts(kept: &Projectors) -> Arc<dyn run_application::LoadoutSource> {
    Arc::new(crate::loadouts::CheckoutLoadouts {
        checkouts: kept.checkouts.clone().unwrap_or_default(),
    })
}

/// Where each child's outputs are kept, from the daemon's home and temp.
fn child_outputs(home: &Path, temp: &Path, kept: &Projectors) -> Arc<ChildOutputRoots> {
    Arc::new(ChildOutputRoots {
        home: home.to_path_buf(),
        temp: temp.to_path_buf(),
        places: kept
            .index
            .clone()
            .map(|index| Arc::new(IndexPlaces(index)) as Arc<dyn OwnerPlaces>),
    })
}

/// The move of each split project's directories to its one id (owner
/// rulings 2026-12-08 and 2026-12-09, `project_move`), from the projects the
/// kept session index holds: each move said in the log, each refusal by its
/// code (tried again at the next start), each move made whole recorded on
/// the project's stream, which is what lets a client name it by its harp.
async fn move_split_projects<E: run_ports::Edge + 'static>(
    fs: &Arc<dyn Fs>,
    home: &Path,
    env: &Arc<process_env::EnvSnapshot>,
    (core, kept): (&InProcessCore<SqliteStore>, &Projectors),
    api: &daemon_api::Api<E>,
    say: &Say,
) {
    use super::project_move::{Mover, Split};
    let Some(index) = &kept.index else {
        return;
    };
    // A fresh daemon's index is empty until its start-up catches it up,
    // which comes after this: asked now it would name no project, and the
    // move would move nothing and say nothing.
    if let Err(failed) = session_index::SessionIndex::caught_up(index.clone())
        .step(core.store(), core.catalog())
        .await
    {
        return said(
            say,
            &format!("no project moved: the session index's catch-up: {failed:?}"),
        );
    }
    // The board is read for open runs, and is as empty as the index until caught
    // up: with none, no move is judged safe.
    let Some(board) = &kept.board else {
        return said(say, "no project moved: no board to read the open runs from");
    };
    if let Err(failed) = daemon_board::caught_up(board.clone())
        .step(core.store(), core.catalog())
        .await
    {
        return said(
            say,
            &format!("no project moved: the board's catch-up: {failed:?}"),
        );
    }
    let projects: Vec<Split> = index
        .index()
        .projects()
        .into_iter()
        .map(|row| Split {
            uid: row.project_id,
            harp: row.harp,
            root: row.root,
        })
        .collect();
    let mover = match Mover::new(Arc::clone(fs), home, Arc::clone(env), liveness_record(kept)) {
        Ok(mover) => mover,
        Err(refused) => return said(say, &format!("no project moved: {refused}")),
    };
    for whole in mover.move_all(&projects, &mut |line| said(say, line)) {
        if let Err(failed) = api.record_project_id_moved(&whole.uid, &whole.harp).await {
            said(
                say,
                &format!(
                    "project {} moved, its move not recorded: {failed}",
                    whole.uid
                ),
            );
        }
    }
}

/// Every hold under the home that names a type this build does not know (an earlier build's, for
/// streams of a store this one never reads) moved aside, the count said ([`crate::held_set_aside`]).
/// A sweep that fails is said and the start goes on: the holds stay where they were, for the
/// flush's own judgement of each record.
fn set_aside_unknown_holds(fs: &Arc<dyn Fs>, home: &Path, say: &Say) {
    match crate::held_set_aside::sweep(fs, home, seconds_now(), &crate::held_set_aside::knows) {
        Ok(Some(set_aside)) => said(say, &set_aside.to_string()),
        Ok(None) => {}
        Err(error) => said(
            say,
            &format!("the holds were not swept for types this build does not know: {error}"),
        ),
    }
}

/// `listener` and the URL it is reached at; it is stopped when it has none.
async fn endpoint_of(listener: HookListener) -> Result<(HookListener, String), String> {
    match run_ports::endpoint_url("127.0.0.1", listener.local_addr().port()) {
        Ok(endpoint) => Ok((listener, endpoint)),
        Err(e) => {
            let _ = listener.stop().await;
            Err(coded_diagnostic::Diagnostic::code(&e).to_string())
        }
    }
}

/// The delivery of the holds a judged run's session left, at the daemon's
/// start.
fn start_flush(
    fs: &Arc<dyn Fs>,
    home: &Path,
    edge: &Arc<CoreEdge>,
    stamp: &str,
) -> Arc<super::flush::StartFlush<CoreEdge>> {
    Arc::new(super::flush::StartFlush {
        fs: Arc::clone(fs),
        home: home.to_path_buf(),
        edge: Arc::clone(edge),
        stamp: stamp.to_string(),
    })
}

/// The daemon's engines, as a live session's re-assembled context is
/// handed through them (step 10c U13), by name.
struct EngineDeliveries(Vec<Arc<dyn run_ports::Engine>>);

impl EngineDeliveries {
    /// Deliveries through each hosted engine.
    fn of(engines: &[daemon_application::HostedEngine]) -> EngineDeliveries {
        EngineDeliveries(
            engines
                .iter()
                .map(|hosted| Arc::clone(&hosted.engine))
                .collect(),
        )
    }
}

impl daemon_api::Deliveries for EngineDeliveries {
    fn engine(&self, name: &str) -> Option<Arc<dyn run_ports::Engine>> {
        self.0.iter().find(|engine| engine.name() == name).cloned()
    }
}

/// The daemon advertised the moment it is bound (`own` published, so a
/// client finds a warming daemon and waits for its readiness instead of
/// starting another), then the launcher's first step (T18): the runs other
/// processes, and a killed daemon, left are swept (their checkouts let go,
/// OD-19) and its read models caught up. A start-up that failed (its
/// catch-up or its sweep) is still served (owner ruling OD-52), loud: the
/// log says so and `shared` keeps why, which `GetDaemon` answers as a
/// warning and every command that reaches it says. On a failure to publish,
/// the launcher is let go and why is answered.
async fn advertised_and_swept(
    mut launcher: Daemon<CoreEdge>,
    core: &InProcessCore<SqliteStore>,
    (files, shared): (&DaemonFiles, &Shared),
    (own, readiness): (&Discovery, &Readiness),
    (say, phases): (&Say, &Phases),
) -> Result<Daemon<CoreEdge>, String> {
    // The services it will probe, shown while it starts: computed once.
    let probes = probes::Probes::computed();
    shared.probed(probes.pending());
    // Under test-support, held while `test-hold-at` names `unpublished`: the
    // listener is bound and the discovery file is not yet there.
    held_at(files, "unpublished", say);
    if let Err(e) = files.publish(own) {
        drop(launcher);
        return Err(format!("the discovery file cannot be written: {e}"));
    }
    said(say, &format!("bound at {}", own.endpoint));
    said(say, &phases.lap("the discovery file published"));
    // Under test-support, held while `test-hold-at` names `warming`.
    #[cfg(feature = "test-support")]
    files.hold_at("warming");
    if let Err(detail) = started_up(&mut launcher, core, files).await {
        said(say, &incomplete_line(&detail));
        shared.start_up_failed_with(Some(detail));
    }
    said(
        say,
        &phases.lap("the launcher's start-up (catch-ups and sweep)"),
    );
    become_ready(&probes, core.store(), shared, readiness, say).await;
    said(say, &phases.lap("the readiness probes"));
    Ok(launcher)
}

/// Ready once the probes of the daemon's domain (`probes`, run over `store`)
/// have all passed: its phase is then SERVING and its readiness SERVING. One
/// that failed leaves it NOT_SERVING and STARTING, the failed probe in its
/// status and its log; the probes run once, at start-up.
async fn become_ready<S: angzarr_embedded::EventStore>(
    probes: &probes::Probes,
    store: &S,
    shared: &Shared,
    readiness: &Readiness,
    say: &Say,
) {
    let report = probes.run(store).await;
    shared.probed(report.clone());
    if !probes::passed(&report) {
        for failed in report
            .iter()
            .filter(|probe| !probes::passed(std::slice::from_ref(probe)))
        {
            said(
                say,
                &format!(
                    "not ready: the {} probe failed: {}",
                    failed.service,
                    failed.why.as_ref().map_or("", |why| why.code.as_str())
                ),
            );
        }
        return;
    }
    shared.started_up();
    readiness.ready().await;
}

/// What the log says of a start-up that failed (OD-52), `detail` its why.
fn incomplete_line(detail: &str) -> String {
    format!(
        "WARNING: the start-up catch-up failed: {detail}; serving anyway, and \
         what it answers may be missing events until a later catch-up \
         succeeds (tried again each round)"
    )
}

/// While the start-up has failed (OD-52), it is tried again (its catch-up
/// and its sweep, as at the start): once it succeeds the warning is
/// cleared and the log says so; failing again, its why is the latest.
async fn started_up_again<E: run_ports::Edge + 'static>(
    launcher: &mut Daemon<E>,
    core: &InProcessCore<SqliteStore>,
    (files, shared): (&DaemonFiles, &Shared),
    say: &Say,
) {
    // Each round's first act, before it folds anything: a test holds the
    // daemon here (`test-hold-at` naming `round`, test-support), so what it
    // seeds meanwhile is folded whole.
    held_at(files, "round", say);
    if daemon_api::Hosting::start_up_failed(shared).is_none() {
        return;
    }
    match started_up(launcher, core, files).await {
        Ok(_) => {
            shared.start_up_failed_with(None);
            said(
                say,
                "the start-up catch-up, tried again, succeeded: its warning is cleared",
            );
        }
        Err(detail) => shared.start_up_failed_with(Some(detail)),
    }
}

/// The launcher's start-up (T18): its read models caught up with the
/// store's log, then its sweep.
#[cfg(not(feature = "test-support"))]
async fn started_up<E: run_ports::Edge + 'static>(
    launcher: &mut Daemon<E>,
    core: &InProcessCore<SqliteStore>,
    _: &DaemonFiles,
) -> Result<Vec<daemon_application::Swept>, String> {
    launcher.start_up(core.store(), core.catalog()).await
}

/// Under test-support, failed while the switch
/// ([`DaemonFiles::start_up_fails`]) is there, its why the switch's line
/// (OD-52).
#[cfg(feature = "test-support")]
async fn started_up<E: run_ports::Edge + 'static>(
    launcher: &mut Daemon<E>,
    core: &InProcessCore<SqliteStore>,
    files: &DaemonFiles,
) -> Result<Vec<daemon_application::Swept>, String> {
    match files.start_up_fails() {
        Some(why) => Err(why),
        None => launcher.start_up(core.store(), core.catalog()).await,
    }
}

/// Where the daemon's API reads a trust (step 8 U1): a project's previewed
/// at its registered root over `home` and `temp`, and the trust index `kept`
/// registered in the kernel.
fn trusting(kept: &Projectors, (home, temp): (&Path, &Path)) -> daemon_api::Trusting {
    daemon_api::Trusting {
        trusts: Arc::new(super::places::ProjectTrusts {
            home: home.to_path_buf(),
            temp: temp.to_path_buf(),
        }),
        index: kept.trusts.clone().unwrap_or_default(),
    }
}

/// The daemon's sealing: each project's key set, the key ctxloom generated for
/// it, cached by the key file's stat, the ids
/// of its keys told to the project's stream through the core's own edge.
fn project_sealing(
    fs: &Arc<dyn Fs>,
    (kept, edge): (&Projectors, &Arc<CoreEdge>),
    home: &Path,
) -> Arc<dyn run_ports::Sealing> {
    let index = kept.index.clone().unwrap_or_default();
    let secrets = ctxloom_sealing::StoredSecrets::new(Arc::clone(fs), home);
    Arc::new(sealing_application::ProjectSealing::new(
        Arc::new(super::project_secrets::Registered {
            index: index.clone(),
        }),
        Arc::new(super::project_secrets::Cached::new(
            Arc::clone(fs),
            Arc::new(secrets),
            home,
        )),
        Arc::new(ctxloom_sealing::AngzarrSealer),
        Arc::new(super::project_secrets::Announcing {
            edge: Arc::clone(edge),
            index,
            runtime: tokio::runtime::Handle::current(),
        }),
    ))
}

/// A crash between a key's temp file and its move leaves
/// `seal.key.<hex>.tmp` in the project's key directory: swept as the daemon
/// starts (it alone holds keys), the count said and never a content.
fn sweeps_seal_key_temps(fs: &Arc<dyn Fs>, home: &Path, say: &Say) {
    let swept = ctxloom_sealing::sweep_orphan_temps(&**fs, home);
    if swept > 0 {
        said(
            say,
            &format!("swept {swept} orphan seal key temp file(s) a crash left"),
        );
    }
}

/// The API the daemon serves: `api`, a project's context assembled from its
/// registered root (slice 3 step 6), and a child's hand-off planned, judged
/// and kept here (slice 4 U3), over `home`, `temp` and the `engines` its
/// children are hosted on, and the interactive sessions `terminals`
/// prepares (U5), and the trusts it reads through `kept`'s trust index
/// (step 8 U1).
fn served(
    api: daemon_api::Api<CoreEdge>,
    (fs, files, clock, env): (
        &Arc<dyn Fs>,
        &DaemonFiles,
        library_station::Clock,
        &Arc<process_env::EnvSnapshot>,
    ),
    (home, temp, stamp, store): (
        &Path,
        &Path,
        &str,
        Arc<angzarr_embedded::angzarr_store_sqlite::SqliteStore>,
    ),
    (engines, terminals, kept, sealing): (
        &[daemon_application::HostedEngine],
        &Arc<daemon_application::Terminals>,
        &Projectors,
        &Arc<dyn run_ports::Sealing>,
    ),
) -> Arc<dyn daemon_api::Calls> {
    let vcs = Arc::new(worktree_git::GitLibraryVcs::new(
        Arc::clone(fs),
        worktree_git::Git::on(Arc::clone(fs), Arc::clone(env)),
    ));
    // Shared, so what follows from a run it hosts (a distill's write, step
    // 10b) reaches it once the call that started the run has answered.
    daemon_api::Api::shared(
        // The sessions it prepares (U5); under test-support, a library
        // write's kill points (step 10b U3).
        api.preparing_terminals(Arc::clone(terminals))
            .dying_at_writes(write_kills(files))
            // The library's reads (step 10a U2): each at the caller's
            // directory, in its environment.
            .reading(Arc::new(super::places::ProjectLibraries {
                home: home.to_path_buf(),
                temp: temp.to_path_buf(),
            }))
            // A project's seal key moved to and from a file by the daemon
            // (ONE WRITER): the keys are the daemon's alone.
            .keying(Arc::new(super::key_files::KeyFiles {
                fs: Arc::clone(fs),
                home: home.to_path_buf(),
                facts: Arc::new(super::project_secrets::Registered {
                    index: kept.index.clone().unwrap_or_default(),
                }),
            }))
            .handing_off(
                crate::launch_plans::launch_plans((home, temp), engines),
                Arc::clone(sealing),
            )
            // Other tools' files, planned where the caller stands and
            // written as one sequence (step 10c U10).
            .writing_foreign(Arc::new(super::foreign::ForeignWriters {
                home: home.to_path_buf(),
                temp: temp.to_path_buf(),
            }))
            // The setup reads, each answered where the caller stands (step
            // 10c U5, U6).
            .reading_setup(Arc::new(super::setup_reads::SetupReaders {
                home: home.to_path_buf(),
                temp: temp.to_path_buf(),
                stamp: stamp.to_string(),
                dead_letters: Some(super::dead_letters::source(
                    store,
                    kept.board.clone().unwrap_or_default(),
                )),
            }))
            // The remotes', the lock's and the cache's writes, planned
            // where the caller stands, git in its environment (step 10c U4).
            .writing_deps(Arc::new(super::deps::DepsWriters {
                home: home.to_path_buf(),
                temp: temp.to_path_buf(),
            }))
            // The trusts it reads (step 8 U1).
            .trusting(trusting(kept, (home, temp)))
            // A site's station attachment read.
            .stationing_with(|| station_desk(kept))
            // The asks it records and reads (step 8 U4).
            .approving(daemon_api::Approving {
                index: kept.approvals.clone().unwrap_or_default(),
                names: Arc::new(FreshAskNames),
            })
            // The log `top` follows, one timeline a session.
            .timelining(kept.timelines.clone().unwrap_or_default())
            // Each library read observes its trees first (step 10a U2),
            // reconciled against the checkouts its kernel projects.
            .observing(daemon_api::Observing {
                checkouts: kept.checkouts.clone().unwrap_or_default(),
                harps: Arc::new(super::places::TreeHarps(Arc::clone(fs))),
                observers: Arc::new(super::places::CallerGits {
                    fs: Arc::clone(fs),
                    home: home.to_path_buf(),
                    vcs: Arc::clone(&vcs),
                    scanner: Arc::new(super::places::TreeScanner::new(Arc::clone(fs))),
                }),
                // A write's change is one atomic operation (step 10b U8).
                operations: Arc::new(content_fs::TreeOperations::new(Arc::clone(fs))),
                // Each change recorded as a revision where the tree is a
                // repository ctxloom owns (the home library is made whole as
                // one, D-layout).
                versioning: Some(Arc::clone(&vcs) as Arc<dyn ctxloom_ports::LibraryVcs>),
                // A kept trash slot's age is told by it (G12).
                clock,
                // `clean` measures a tree's cache (step 10b U9).
                caches: Arc::new(super::places::TreeCaches(Arc::clone(fs))),
            }),
    )
}

/// The `Ctxloom` service as the listener serves it.
#[cfg(not(feature = "test-support"))]
fn api_served<S>(service: S, _: &Say) -> S {
    service
}

/// Under test-support, the service telling the daemon's log each call
/// made of it (`served <path>`): a test counts the calls a command made
/// (OD-55: none asks `GetDaemon` for the daemon's warnings).
#[cfg(feature = "test-support")]
fn api_served<S>(service: S, say: &Say) -> daemon_api_grpc::Told<S> {
    let say = Arc::clone(say);
    daemon_api_grpc::telling(
        service,
        Arc::new(move |path: &str| said(&say, &format!("served {path}"))),
    )
}

/// Where an owner session is, as the session index records it.
trait OwnerPlaces: Send + Sync {
    /// The place of the session whose stream root is `owner`.
    fn place(&self, owner: &angzarr_embedded::v1::Uuid) -> Option<runs_application::OwnerPlace>;
}

/// What a session's record says of where it is: its outputs folder and its
/// project, by id.
fn place_of(record: &session_index::SessionRecord) -> runs_application::OwnerPlace {
    runs_application::OwnerPlace {
        output_dir: record.output_dir.clone(),
        project_id: record.project_id.clone(),
    }
}

/// The places the session index holds.
struct IndexPlaces(session_index::SessionIndexes);

impl OwnerPlaces for IndexPlaces {
    /// Read on the blocking side as the gates' other reads are.
    fn place(&self, owner: &angzarr_embedded::v1::Uuid) -> Option<runs_application::OwnerPlace> {
        let id = uuid::Uuid::from_slice(&owner.value)
            .ok()?
            .hyphenated()
            .to_string();
        let read = || {
            held_projection::blocking_side::run(|| {
                let index = self.0.index();
                Some(place_of(&index.find_by_id(&id)?))
            })
        };
        match tokio::runtime::Handle::try_current() {
            Ok(runtime)
                if runtime.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread =>
            {
                tokio::task::block_in_place(read)
            }
            _ => read(),
        }
    }
}

/// Where a child's outputs go: beside its owner's, as the owner's recorded
/// location says, for a child in its owner's project (the same project id);
/// a child launched into another project keeps its target project's.
struct ChildOutputRoots {
    home: PathBuf,
    temp: PathBuf,
    places: Option<Arc<dyn OwnerPlaces>>,
}

impl runs_application::ChildOutputs for ChildOutputRoots {
    fn output_dir(
        &self,
        owner: &angzarr_embedded::v1::Uuid,
        launch: &sessions::LaunchChild,
    ) -> Option<String> {
        let place = self.places.as_ref().and_then(|places| places.place(owner));
        match runs_application::output_source(
            place.as_ref(),
            &launch.child_project_id,
            &launch.harp,
        ) {
            runs_application::OutputSource::Owner(beside) => return beside.ok().flatten(),
            runs_application::OutputSource::TargetConfig => {}
        }
        // R-xproj-config (owner ruling 2026-12-12): a child launched into
        // another project reads THAT project's config and runs under its rules.
        // The reader belongs to the child's own runner (S14); until it exists
        // the daemon reads it here. Its harp is a client's, so it is one
        // segment of the outputs root, or no folder.
        runs_application::harp_segment(&launch.harp).ok()?;
        let root =
            super::child_output_root(&self.home, &self.temp, &launch.child_root, &BTreeMap::new())
                .ok()?;
        Some(format!("{}/{}", root.trim_end_matches('/'), launch.harp))
    }
}

/// The grants the board's sessions were launched with: where the gate reads
/// the delegation limit a launch is decided on.
struct BoardLimits(daemon_board::Boards);

impl runs_application::DelegationLimits for BoardLimits {
    /// Read on the blocking side: the gate stamps on the coordinator's async
    /// path, where a read model's lock is never taken off the blocking side
    /// (a worker that waits on one parks, and the daemon answers nothing once
    /// all are). On a multi-thread runtime the worker hands its queue on while
    /// it reads (`block_in_place`); a current-thread one has no other worker to
    /// park, and the lock is held for microseconds.
    fn limit_of(&self, session: &angzarr_embedded::v1::Uuid) -> Option<u32> {
        let id = uuid::Uuid::from_slice(&session.value)
            .ok()?
            .hyphenated()
            .to_string();
        let read = || {
            held_projection::blocking_side::run(|| {
                let board = self.0.board();
                let grant = board.session(&id)?.grant.as_ref()?;
                Some(grant.delegation_limit)
            })
        };
        match tokio::runtime::Handle::try_current() {
            Ok(runtime)
                if runtime.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread =>
            {
                tokio::task::block_in_place(read)
            }
            _ => read(),
        }
    }
}

/// Where each child's runner keeps its bootstrap token and its log, a
/// directory per run, beside the daemon's log.
const RUNNERS_DIR: &str = "runners";

/// `launcher`, hosting its driven children under runner processes when the
/// daemon has `runners` (the hosting switch), reaching it at `endpoint`
/// with the certificate of `identity`; as it is otherwise.
fn under_runners(
    launcher: Daemon<CoreEdge>,
    runners: Option<crate::runner_hosting::Runners>,
    (fs, files, env): (&Arc<dyn Fs>, &DaemonFiles, &process_env::EnvSnapshot),
    (endpoint, identity): (&str, &local_record::TlsIdentity),
) -> Daemon<CoreEdge> {
    let Some(runners) = runners else {
        return launcher;
    };
    let reach = ctxloom_compose::daemon::DaemonReach {
        endpoint: endpoint.to_string(),
        cert: identity.public().clone(),
    };
    let dir = files.log_path().with_file_name(RUNNERS_DIR);
    let hosts = runners.hosts(fs, (runner_program(), dir), reach, runner_env(env));
    launcher.hosting_runners(Arc::new(hosts), Arc::new(OsTokenSource))
}

/// The station RPC's use case (`GetSiteStatus`): the daemon's station index.
fn station_desk(kept: &Projectors) -> Arc<dyn daemon_api::Stations> {
    Arc::new(super::station_desk::StationDesk {
        stations: kept.stations.clone().unwrap_or_default(),
    })
}

/// The binary a runner process runs: this one, its hidden runner verb.
fn runner_program() -> PathBuf {
    let running = ctxloom_compose::program::running();
    Path::new(&running.dir).join(&running.name)
}

/// The environment a runner process is started with: its program's search
/// path, and under test-support the test's lifeline. Everything its engine
/// is started with travels in its launch.
fn runner_env(env: &process_env::EnvSnapshot) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let mut kept = Vec::new();
    if let Some(path) = env.var("PATH") {
        kept.push(("PATH".into(), path.to_os_string()));
    }
    // The settings of the engines' scopes travel to the runner, which places
    // its engine as the daemon places its own.
    for name in [
        scope_systemd::settings::ENGINE_MEMORY_MAX_VARIABLE,
        scope_systemd::settings::ENGINE_SWAP_MAX_VARIABLE,
    ] {
        if let Some(value) = env.non_empty(name) {
            kept.push((name.into(), value.to_os_string()));
        }
    }
    #[cfg(feature = "test-support")]
    for name in [
        run_ports::LIFELINE_VARIABLE,
        ctxloom_compose::daemon::RUNNER_OFFER_VARIABLE,
    ] {
        if let Some(value) = env.non_empty(name) {
            kept.push((name.into(), value.to_os_string()));
        }
    }
    kept
}

/// The listener: the coordinator and the `Ctxloom` service on one socket,
/// each behind the user's bearer and then the judge of its calls' offers, as
/// every RPC is judged (`daemon_api_grpc::Negotiated`). With runners, the
/// runner service beside them, and the transport admitting a runner's
/// bearer as the runner gate judges it (design section 14).
async fn listening(
    edge: &Arc<CoreEdge>,
    files: &DaemonFiles,
    (calls, holders, kept): (
        &Arc<dyn daemon_api::Calls>,
        &daemon_api::Holders,
        &Projectors,
    ),
    ((bearer, identity, runners), outputs): (
        (
            &run_ports::Token,
            &local_record::TlsIdentity,
            Option<&crate::runner_hosting::Runners>,
        ),
        Arc<dyn runs_application::ChildOutputs>,
    ),
    say: &Say,
) -> Result<HookListener, String> {
    let bearers = hook_listener::DaemonBearers::user(bearer.digest());
    let bearers = match runners {
        Some(runners) => bearers.with_runners(Arc::clone(&runners.gate)),
        None => bearers,
    };
    let limits: Arc<dyn runs_application::DelegationLimits> =
        Arc::new(BoardLimits(kept.board.clone().unwrap_or_default()));
    let (first, second) =
        daemon_api_grpc::services(Arc::clone(calls), UserGate::new(bearer), holders.clone());
    HookListener::serve_tcp_beside(
        coordinated(edge, files),
        UserGate::new(bearer)
            .with_limits(Arc::clone(&limits))
            .with_outputs(Arc::clone(&outputs)),
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0),
        (identity.clone(), bearers),
        |coordinator| {
            daemon_api_grpc::gated(
                daemon_api_grpc::negotiated(coordinator, Arc::clone(calls)),
                UserGate::new(bearer)
                    .with_limits(Arc::clone(&limits))
                    .with_outputs(Arc::clone(&outputs)),
            )
        },
        [
            Some(Beside::new(api_served(first, say))),
            Some(Beside::new(api_served(second, say))),
            runners.map(|runners| runners.served(Arc::clone(calls))),
        ]
        .into_iter()
        .flatten(),
    )
    .await
    .map_err(|e| coded_diagnostic::Diagnostic::code(&e).to_string())
}

/// The edge of the daemon's core, which the launcher writes through.
pub(crate) type CoreEdge = embedded_edge::EmbeddedEdge<std::sync::Arc<SqliteStore>>;

/// The edge the coordinator serves the clients' writes through: the core's.
#[cfg(not(feature = "test-support"))]
fn coordinated(edge: &Arc<CoreEdge>, _: &DaemonFiles) -> Arc<CoreEdge> {
    Arc::clone(edge)
}

/// Under test-support, the core's behind the kill switch
/// ([`DaemonFiles::take_die_after_apply`]).
#[cfg(feature = "test-support")]
fn coordinated(edge: &Arc<CoreEdge>, files: &DaemonFiles) -> Arc<Dying<CoreEdge>> {
    Arc::new(Dying {
        inner: Arc::clone(edge),
        files: files.clone(),
    })
}

/// A test-support edge (slice 3 step 4): once a client's `HandleSync` is
/// applied, a daemon that finds the switch file takes it and is killed
/// outright before it answers, as a crash between the apply and the answer
/// would leave it; the daemon started after finds none. Forced, never
/// waited for (the race rule).
#[cfg(feature = "test-support")]
pub(crate) struct Dying<E> {
    inner: Arc<E>,
    files: DaemonFiles,
}

#[cfg(feature = "test-support")]
impl<E: run_ports::Edge + 'static> run_ports::Edge for Dying<E> {
    async fn serve(
        &self,
        book: angzarr_embedded::v1::CommandBook,
        arrival: run_ports::Arrival,
    ) -> Result<angzarr_embedded::Answered, run_ports::Unserved> {
        self.inner.serve(book, arrival).await
    }

    async fn handle(
        &self,
        book: angzarr_embedded::v1::CommandBook,
    ) -> Result<angzarr_embedded::Answered, angzarr_embedded::Failure<angzarr_embedded::Rejected>>
    {
        self.inner.handle(book).await
    }

    async fn record(
        &self,
        book: angzarr_embedded::v1::ReferenceBook,
    ) -> Result<angzarr_embedded::Answered, angzarr_embedded::Failure<angzarr_embedded::Rejected>>
    {
        self.inner.record(book).await
    }

    async fn serve_record(
        &self,
        book: angzarr_embedded::v1::ReferenceBook,
        arrival: run_ports::Arrival,
    ) -> Result<angzarr_embedded::Answered, run_ports::Unserved> {
        self.inner.serve_record(book, arrival).await
    }

    async fn serve_sync(
        &self,
        book: angzarr_embedded::v1::CommandBook,
        projectors: Vec<String>,
        arrival: run_ports::Arrival,
    ) -> Result<run_ports::SyncAnswered, run_ports::Unserved> {
        let answered = self.inner.serve_sync(book, projectors, arrival).await;
        if answered.is_ok() && self.files.take_die_after_apply() {
            // Killed outright: no answer, no drain, no discovery removed.
            std::process::abort();
        }
        answered
    }

    async fn events(
        &self,
        cover: &angzarr_embedded::v1::Cover,
        from: u64,
    ) -> Result<Vec<angzarr_embedded::v1::EventPage>, angzarr_embedded::StoreError> {
        self.inner.events(cover, from).await
    }

    async fn head(
        &self,
        cover: &angzarr_embedded::v1::Cover,
    ) -> Result<u64, angzarr_embedded::StoreError> {
        self.inner.head(cover).await
    }
}

/// A projector that fails after a commit is said in the log, once per
/// failure, naming it and its cause: the commit stands, the caller is answered
/// the failure, and nothing else would say it here.
fn says_failed_projectors(edge: &Arc<CoreEdge>, say: &Say) {
    let say = Arc::clone(say);
    edge.failing(Box::new(move |projector, cause| {
        said(
            &say,
            &format!("ERROR: the projector {projector} failed after a commit: {cause}"),
        );
    }));
}

/// Under test-support (U6): the core's `edge` tells each book it applied to
/// the kill switch, which kills the daemon outright once a book of the step
/// it names is applied, before it is answered: `enqueued` (a run's
/// `EnqueueRun`), `minted` (a `MintSession`), `started` (a
/// `RecordRunnerStarted`), `turn` (a `RecordTurnStarted`), `hook` (a hook's capture
/// fact). Forced, never waited for (the race rule).
#[cfg(feature = "test-support")]
fn dies_at_steps(edge: &Arc<CoreEdge>, files: &DaemonFiles, say: &Say) {
    let files = files.clone();
    // Each command the edge takes, applied or refused, is said as handled.
    let say = Arc::clone(say);
    edge.hearing(Box::new(move |input| {
        if let Some(command) = command_of(input) {
            said(&say, &format!("handled {command}"));
        }
    }));
    edge.telling(Box::new(move |input, _| {
        if let Some(step) = step_of(input) {
            if files.take_die_at(step) {
                std::process::abort();
            }
        }
    }));
}

/// A library write's kill points (step 10b U3, U8; `test-die-at`'s
/// `intended`, `staged`, `trashed`, `renamed`, `done`): under test-support
/// the daemon that finds the switch naming the point it reached takes it
/// and is killed outright; one held there (`test-hold-at`) waits first.
/// Forced, never waited for (the race rule).
#[cfg(feature = "test-support")]
fn write_kills(files: &DaemonFiles) -> daemon_api::library_writes::DiesAt {
    let files = files.clone();
    Arc::new(move |point: &str| {
        files.hold_at(point);
        // A write recorded done and not yet answered is also where the
        // client's write is "applied, before it is answered" (slice 3's
        // `test-die-after-apply`, the retry's switch).
        let applied = point == "done" && files.take_die_after_apply();
        if applied || files.take_die_at(point) {
            std::process::abort();
        }
    })
}

/// The shipped daemon is never killed by a switch.
#[cfg(not(feature = "test-support"))]
fn write_kills(_: &DaemonFiles) -> daemon_api::library_writes::DiesAt {
    Arc::new(|_: &str| {})
}

/// The name of the command an input carries (a fact is not one), as its
/// message is named: what the log says the daemon `handled` (ONE WRITER:
/// every write to the store is a command, and a test reads which).
#[cfg(feature = "test-support")]
fn command_of(input: run_ports::Input<'_>) -> Option<String> {
    let run_ports::Input::Command(book) = input else {
        return None;
    };
    book.page
        .as_ref()?
        .payload
        .as_ref()?
        .type_url
        .rsplit('.')
        .next()
        .map(str::to_string)
}

/// The kill switch's step an input applied is, if any.
#[cfg(feature = "test-support")]
fn step_of(input: run_ports::Input<'_>) -> Option<&'static str> {
    let payload = match input {
        run_ports::Input::Command(book) => book.page.as_ref()?.payload.as_ref()?,
        run_ports::Input::Fact(book) => book.page.as_ref()?.payload.as_ref()?,
    };
    let name = payload.type_url.rsplit('.').next()?;
    Some(match name {
        "EnqueueRun" => "enqueued",
        "MintSession" => "minted",
        "RecordRunnerStarted" => "started",
        "RecordTurnStarted" => "turn",
        "RecordPromptSubmitted"
        | "RecordAssistantText"
        | "RecordToolCall"
        | "RecordToolStarted"
        | "RecordTaskCompleted"
        | "RecordTaskCreated"
        | "RecordInstructionsLoaded"
        | "RecordPromptExpanded"
        | "RecordElicitationAnswered"
        | "RecordElicitationAsked"
        | "RecordEngineSessionEnded"
        | "RecordToolDenied"
        | "RecordNotified"
        | "RecordSubagentStopped"
        | "RecordSubagentStarted"
        | "RecordTurnFailed"
        | "RecordToolFailed"
        | "RecordTurnEnded"
        | "RecordCompaction"
        | "RecordConversationCleared" => "hook",
        _ => return None,
    })
}

/// Where the daemon is, as a child it hosts is told: ctxloom's `home`, the
/// directory of its own program (a launcher's, where it names one, leads
/// instead), the `os` and the user's own home.
fn told(home: &Path, os: String, user_home: Option<PathBuf>) -> Told {
    Told {
        home: home.to_string_lossy().into_owned(),
        program_dir: std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.display().to_string())),
        os,
        user_home: user_home.map(|home| home.to_string_lossy().into_owned()),
    }
}

/// The launcher (T18), composed: its ports over this process's home, the
/// core's `edge` (`home` and `temp` the process's), the folds `kept`
/// registered in the kernel, the daemon's
/// listener as `told`, and the log.
fn launcher(
    fs: &Arc<dyn Fs>,
    (home, temp): (&Path, &Path),
    edge: &Arc<CoreEdge>,
    kept: &Projectors,
    (engines, user_home, env): (
        Vec<daemon_application::HostedEngine>,
        Option<PathBuf>,
        &Arc<process_env::EnvSnapshot>,
    ),
    (told, sealing, wake, daemon_port): (
        Told,
        &Arc<dyn run_ports::Sealing>,
        Arc<tokio::sync::Notify>,
        u16,
    ),
    (say, holders, store): (
        Say,
        daemon_api::Holders,
        Arc<angzarr_embedded::angzarr_store_sqlite::SqliteStore>,
    ),
) -> Daemon<CoreEdge> {
    let lease_seconds = ctxloom_compose::daemon::lease_seconds(env);
    let cap_say = Arc::clone(&say);
    Daemon::new(Ports {
        edge: Arc::clone(edge),
        engines,
        plans: Box::new(Plans {
            home: home.to_path_buf(),
            temp: temp.to_path_buf(),
            user_home,
        }),
        sealing: Arc::clone(sealing),
        homes: Box::new(Homes::new(fs, home)),
        ears: Box::new(Pumps::new(
            tokio::runtime::Handle::current(),
            wake,
            Arc::clone(&say),
            holders,
        )),
        holder: format!("daemon:{}", std::process::id()),
        lease_seconds,
        place: told,
        folds: Folds {
            board: kept.board.clone().unwrap_or_default(),
            pending: kept.pending.clone().unwrap_or_default(),
            index: kept.index.clone().unwrap_or_default(),
            trusts: kept.trusts.clone().unwrap_or_default(),
            approvals: kept.approvals.clone().unwrap_or_default(),
            timelines: kept.timelines.clone().unwrap_or_default(),
            checkouts: kept.checkouts.clone().unwrap_or_default(),
            launches: kept.launches.clone().unwrap_or_default(),
            stations: kept.stations.clone().unwrap_or_default(),
            run_feed: kept.run_feed.clone().unwrap_or_default(),
        },
        say: Box::new(move |line: &str| said(&say, line)),
    })
    // A child's program found on its own PATH, as every launch's (T10), and
    // started, where no runner hosts it, in a memory-capped scope of its own:
    // a runaway engine meets its cap and dies alone, never taking the
    // daemon and every other session with it.
    .finding(Arc::new(ctxloom_compose::engine_scope::placed_by_env(
        host_launcher::HostLauncher::default().searching(Arc::clone(fs)),
        (Arc::clone(fs), env),
        Arc::new(move |line: &str| said(&cap_say, line)),
    )))
    .closing_idle(crate::idle_config::home_periods(fs, (home, temp), env))
    // A child follows its agent's `workspace` (s4-Q11): its checkout under
    // ctxloom's home, let go WIP-safe at its exit and, lost, at the next
    // start's sweep (OD-19).
    .placing(Arc::new(Workspaces {
        fs: Arc::clone(fs),
        home: home.to_path_buf(),
        env: Arc::clone(env),
        dirs: Arc::new(super::project_dirs::RegistryDirs::new(Arc::clone(fs), home)),
    }))
    // A container session's child starts in a container, or is refused: the
    // daemon never starts it on the host.
    .containing(super::containers::container_launcher(
        (home, temp),
        fs,
        env,
        daemon_port,
    ))
    // The containers of a lost run, removed by the sweep and the reaper
    // before a re-host can meet them.
    .removing(super::containers::container_releases(home, fs, env))
    // The dead letters the store keeps, each told to its stream's owner once.
    .surveying_letters(Arc::new(super::dead_letters::StoreLetters(store)))
}

/// How long past its drain's time a draining daemon that hosts nothing
/// still stays for the live frontends of its home ([`stays_for`]): a
/// frontend asked to stop then (by the drain's end, or by itself at its
/// notice's `stop_at`) stops its TUI within its grace (20 s) and reports its
/// end, with a margin.
const FRONTENDS_GRACE: Duration = Duration::from_secs(30);

/// Whether a draining daemon that hosts nothing still stays (owner ruling,
/// 2026-11-16: PREVENT the early drain exit): while a frontend of its home
/// is live (`live`, by its lock: a frontend gone without reporting reads
/// free, so it holds nothing) and its drain's time and [`FRONTENDS_GRACE`]
/// after it have not passed (`within`), so a frontend's last reports reach
/// a daemon. A plain stop (`plain`) never stays.
fn stays_for(live: &[u32], within: bool, plain: bool) -> bool {
    !plain && within && !live.is_empty()
}

/// Whether the round counts as the daemon's activity, which holds off its
/// idle exit: it did work (`busy`), hosts children, or hosts a session it
/// prepared for a frontend.
fn keeps_running(busy: bool, children: usize, terminals: usize) -> bool {
    busy || children > 0 || terminals > 0
}

/// Whether a stop taken ends what the launcher hosts: when it was asked to
/// (`end_hosted`), or when it hosts anything at all. The plain stop was
/// accepted because the daemon hosted nothing, but that was read from the
/// last round's snapshot: a run hosted since would otherwise keep the daemon
/// alive for as long as it lives, past a stop already answered.
fn ends_hosted(end_hosted: bool, hosting: usize) -> bool {
    end_hosted || hosting > 0
}

/// Whether the loop is to begin handing over now: it was asked to drain
/// (`asked`), is not already handing over, and is not deaf to drains.
fn drain_begins(handing_over: bool, deaf: bool, asked: bool) -> bool {
    !handing_over && !deaf && asked
}

/// Tick until the daemon is asked to stop, its single-instance lock file
/// is no longer the one it holds (`held`: removed or replaced, so it
/// excludes nobody), its home's ctxloom directory is gone, another daemon's discovery replaced its own (`own`, in
/// `files`) or was removed, or it has had nothing to do for its idle time
/// ([`why_it_exits`]). It never advertises itself again (owner, 2026-11-17). A store lost
/// for good or a wedged writer ends it in failure instead ([`crate::store_end`]).
async fn run<E: run_ports::Edge + 'static>(
    launcher: &mut Daemon<E>,
    core: &InProcessCore<SqliteStore>,
    (files, own, held): (&DaemonFiles, &Discovery, &Instance),
    (pace, shared, terminals, lifeline): (
        Pace,
        &Arc<Shared>,
        &daemon_application::Terminals,
        &Lifeline,
    ),
    (say, readiness): (&Say, &Readiness),
) -> Result<(), String> {
    let mut quiet_since = Instant::now();
    // Asked to stop through its API (`StopDaemon`): drain, its hosted
    // engines ended first when asked `even_if_live` (S12), or handed over
    // when asked to drain (s4-Q4).
    let mut stopping = false;
    let mut handing_over = false;
    let mut staying = Staying::new();
    let mut leaving = false;
    let watch = crate::store_end::StoreWatch::of(core.runtime_conditions());
    loop {
        // Taken before the conditions are read, so a change between the two
        // wakes this round's wait.
        let store_changed = watch.next_change();
        store_ended(&watch, stopping, say)?;
        // Said only: neither condition changes health, readiness or the loop.
        for drain in watch.drains() {
            said(say, &drain.to_string());
        }
        shared.tell(
            launcher.hosted_runs(),
            launcher.frontend_pids(),
            quiet_since,
        );
        if let Some(why) = why_it_exits(files, own, held) {
            said(say, why);
            return Ok(());
        }
        // Under test-support, a daemon told to wedge its loop stops here for
        // good, as one stuck in a deadlock does.
        if wedge_loop(files) {
            said(say, "test-wedge-loop: the loop is wedged");
            loop {
                std::thread::park();
            }
        }
        // Under test-support, a daemon told to be deaf takes a stop and a
        // drain and ignores them (`ctxloom daemon stop`'s what-will-not-stop).
        let deaf = deaf_to_stop(files);
        if let Some(end_hosted) = shared.take_stop().filter(|_| !deaf) {
            if ends_hosted(end_hosted, launcher.hosting()) {
                said(say, "asked to stop even if live: ending what it hosts");
                launcher.end_all().await;
            }
            stopping = true;
            staying.plain = true;
        }
        // Under test-support, outliving the test that started it is the
        // stop even if live: what it hosts ended, then it exits.
        if !stopping && lifeline.cut() {
            said(say, "its test is gone: ending what it hosts");
            launcher.end_all().await;
            stopping = true;
            staying.plain = true;
        }
        // Asked to drain (`daemon stop --drain`, `ctxloom daemon stop <duration>`,
        // a SIGTERM; OD-54): it hands what it hosts over to the next daemon,
        // and exits once it hosts nothing.
        if drain_begins(
            handing_over,
            deaf,
            daemon_api::Hosting::draining(shared.as_ref()),
        ) {
            said(say, "asked to drain: handing what it hosts over");
            launcher.hand_over();
            handing_over = true;
            stopping = true;
            // From the moment it was asked, the period its deadline gives is
            // exactly what was asked, however late the loop saw it.
            staying.began = Some(shared.drain_began().unwrap_or_else(Instant::now));
        }
        if handing_over {
            staying.drain_round(shared, launcher, say).await;
        }
        // From the round that takes a plain stop, a drain, or finds its test
        // gone, it is not ready: clients wait for its successor (owner,
        // 2026-12-04). A draining daemon still stays for its frontends' last
        // reports: they keep the connections they have, and only a client
        // that waits for readiness is held back.
        if (staying.plain || handing_over) && !leaving {
            leaving = true;
            shared.begin_leaving(staying.plain, readiness).await;
            held_at(files, "leaving", say);
        }
        let draining = stopping;
        // A drain's daemon stays for the live frontends of its home (owner
        // ruling, 2026-11-16), so their last reports reach it.
        if draining {
            let live = launcher.frontend_pids();
            // A session it prepared is hosted on a thread that holds the
            // core until it sees its run end: the daemon exits once those
            // are done too (a plain stop does not wait: it ends them), or
            // its store would close under a holder.
            let prepared = terminals.hosting() > 0 && !staying.plain;
            if launcher.hosting() == 0
                && !staying.stays(
                    handing_over,
                    shared.drain_period(staying.start()),
                    live,
                    say,
                )
                && !prepared
            {
                return Ok(());
            }
        }
        // Armed before the round reads (S-N2): a commit during it is not
        // missed.
        // Under test-support, killed outright while a hosted child's turn is
        // in flight, when the switch says so (U6).
        #[cfg(feature = "test-support")]
        if launcher.in_flight() && files.take_die_at("turn") {
            std::process::abort();
        }
        let commit = core.store().next_commit();
        let round = shared.round_starts();
        // A start-up that failed is tried again first (OD-52).
        started_up_again(launcher, core, (files, shared.as_ref()), say).await;
        let busy = launcher.tick(core.store(), core.catalog(), draining).await;
        shared.round_done(round);
        // A session it prepares (asked for, or its frontend's TUI running)
        // keeps it: its frontend is a client it serves (U5).
        let kept = keeps_running(busy, launcher.hosting(), terminals.hosting());
        if idle_exit(&mut quiet_since, kept, launcher, (files, pace), say) {
            return Ok(());
        }
        // The push: a commit through this process's store handles (the
        // daemon's own writes, its listener's hooks) wakes the next round at
        // once; another process's (a CLI command's) is seen by the poll on
        // `change_token` (S-N4: the required fallback).
        // A child's word (its pump) and a drain or a stop wake it too.
        let woken = either(either(commit, shared.wake.notified()), store_changed);
        let _ = tokio::time::timeout(pace.poll, woken).await;
    }
}

/// One round's idle accounting: what keeps the daemon (`kept`) restarts its quiet time; once it
/// has been quiet for the idle limit and no run any process started is live, it is to exit.
fn idle_exit<E: run_ports::Edge + 'static>(
    quiet_since: &mut Instant,
    kept: bool,
    launcher: &Daemon<E>,
    (files, pace): (&DaemonFiles, Pace),
    say: &Say,
) -> bool {
    if kept {
        *quiet_since = Instant::now();
        said_idle_passed(files, say, "what it hosts");
    } else if quiet_since.elapsed() >= idle_limit(files, pace) {
        // M9: a run any process started and has not ended (an
        // interactive session the CLI runs) keeps it, once the runs
        // whose owner is gone are ended; asked only at the idle limit,
        // which is when it matters.
        match launcher.live_run_count() {
            0 => {
                said(say, "idle: exiting");
                return true;
            }
            _ => {
                *quiet_since = Instant::now();
                said_idle_passed(files, say, "a live run");
            }
        }
    }
    false
}

/// A store lost for good or a wedged writer is mended by a restart alone: the
/// daemon ends in failure, said and returned as the coded cause, which its
/// supervisor reads as a crash and restarts (owner ruling 2026-12-16). Not
/// while it is already `stopping`: that stop, asked for, is clean.
fn store_ended(
    watch: &crate::store_end::StoreWatch,
    stopping: bool,
    say: &Say,
) -> Result<(), String> {
    match watch.ended().filter(|_| !stopping) {
        Some(end) => {
            let detail = end.to_string();
            said(say, &detail);
            Err(detail)
        }
        None => Ok(()),
    }
}

/// Under test-support, held while `test-hold-at` names `point`.
#[cfg(feature = "test-support")]
fn held_at(files: &DaemonFiles, point: &str, say: &Say) {
    if files.is_held_at(point) {
        said(say, &format!("test-hold-at: held at {point}"));
    }
    files.hold_at(point);
}

#[cfg(not(feature = "test-support"))]
fn held_at(_: &DaemonFiles, _: &str, _: &Say) {}

/// The idle limit of this round: the pace's; under test-support, the
/// switch's while it is there (`test-idle-seconds`).
#[cfg(feature = "test-support")]
fn idle_limit(files: &DaemonFiles, pace: Pace) -> Duration {
    files.idle_override().unwrap_or(pace.idle)
}

#[cfg(not(feature = "test-support"))]
fn idle_limit(_: &DaemonFiles, pace: Pace) -> Duration {
    pace.idle
}

/// Under test-support, while the idle switch is there, the log says each
/// round the daemon was kept by something (`why`), so the test that forced
/// the idle limit down learns the daemon looked at it and stayed: the
/// evidence of "it still serves", never a wait for time to pass.
#[cfg(feature = "test-support")]
fn said_idle_passed(files: &DaemonFiles, say: &Say, why: &str) {
    if files.idle_override().is_some() {
        said(say, &format!("idle limit passed: kept by {why}"));
    }
}

#[cfg(not(feature = "test-support"))]
fn said_idle_passed(_: &DaemonFiles, _: &Say, _: &str) {}

/// What a draining daemon that hosts nothing stays for: the live frontends
/// of its home ([`stays_for`]).
struct Staying {
    /// When its drain began, on this process's clock.
    began: Option<Instant>,
    /// Asked the plain stop (never a drain's): it stays for no frontend.
    plain: bool,
    /// The live frontends it last said it stays for.
    said_for: Vec<u32>,
    /// The timeout the frontends were last told of.
    told: Option<Duration>,
    /// Whether the frontends were asked to stop.
    stopped: bool,
}

impl Staying {
    fn new() -> Staying {
        Staying {
            began: None,
            plain: false,
            said_for: Vec::new(),
            told: None,
            stopped: false,
        }
    }

    /// When its drain began (now, if it has not).
    fn start(&self) -> Instant {
        self.began.unwrap_or_else(Instant::now)
    }

    /// A draining round: the drain's period, read again each round (owner,
    /// 2026-11-15: a `daemon.drain_timeout` changed while it drains is the
    /// drain's; and a later request's deadline, 2026-12-03), is said and
    /// given the launcher when it changed; each live frontend is told when
    /// it will be stopped, and asked to stop once the drain's time has passed.
    async fn drain_round<E: run_ports::Edge + 'static>(
        &mut self,
        shared: &Shared,
        launcher: &mut Daemon<E>,
        say: &Say,
    ) {
        let began = self.start();
        let period = shared.drain_period(began);
        if period != launcher.hand_over_period() {
            let left = Duration::from_secs(
                period.saturating_sub(began.elapsed()).as_secs_f64().round() as u64,
            );
            said(
                say,
                &format!("the drain ends in {}", duration_text::format_exact(left)),
            );
            launcher.hand_over_within(period);
        }
        self.tell_and_stop(launcher, period, say).await;
    }

    /// Tell each live frontend how long it has (again when the timeout
    /// changed), and ask each to stop once `period` has passed since the
    /// drain began.
    async fn tell_and_stop<E: run_ports::Edge + 'static>(
        &mut self,
        launcher: &mut Daemon<E>,
        period: Duration,
        say: &Say,
    ) {
        let Some(began) = self.began else { return };
        if self.told != Some(period) {
            self.told = Some(period);
            // Told in whole seconds, as the shutdown says it.
            let left = Duration::from_secs(
                period.saturating_sub(began.elapsed()).as_secs_f64().round() as u64,
            );
            let text = super::drain::notice_text(left);
            for pid in launcher.notify_frontends(&text).await {
                said(say, &format!("told the frontend pid {pid}: {text}"));
            }
        }
        if !self.stopped && began.elapsed() >= period {
            self.stopped = true;
            for pid in launcher.stop_frontends("drain").await {
                said(say, &format!("asked the frontend pid {pid} to stop"));
            }
        }
    }

    /// Whether the daemon, hosting nothing and `handing_over` (a drain) or
    /// stopping, stays this round, its drain's time `period` and the
    /// frontends `live`; said in the log as the frontends it stays for
    /// change, and when it leaves any.
    fn stays(&mut self, handing_over: bool, period: Duration, live: Vec<u32>, say: &Say) -> bool {
        let live = match handing_over && !self.plain {
            true => live,
            false => Vec::new(),
        };
        let within = self
            .began
            .is_some_and(|began| began.elapsed() < period + FRONTENDS_GRACE);
        if !stays_for(&live, within, self.plain) {
            if !live.is_empty() && !self.plain {
                said(
                    say,
                    &format!(
                        "after the drain's {} and {} more, the frontends {} still run: exiting",
                        duration_text::format_exact(period),
                        duration_text::format_exact(FRONTENDS_GRACE),
                        pids_said(&live)
                    ),
                );
            } else if self.said_for.is_empty() && !self.plain {
                said(
                    say,
                    "draining: no live frontend and nothing hosted: exiting",
                );
            }
            return false;
        }
        if live != self.said_for {
            said(
                say,
                &format!(
                    "draining: hosting nothing, it stays for the live frontends {} \
                     (their last reports are this daemon's)",
                    pids_said(&live)
                ),
            );
            self.said_for = live;
        }
        true
    }
}

/// Process ids as the log says them: `pid 1, pid 2`.
fn pids_said(pids: &[u32]) -> String {
    pids.iter()
        .map(|pid| format!("pid {pid}"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whichever of `a` and `b` is ready first.
async fn either(a: impl std::future::Future, b: impl std::future::Future) {
    let mut a = std::pin::pin!(a);
    let mut b = std::pin::pin!(b);
    std::future::poll_fn(|cx| {
        match a.as_mut().poll(cx).is_ready() || b.as_mut().poll(cx).is_ready() {
            true => std::task::Poll::Ready(()),
            false => std::task::Poll::Pending,
        }
    })
    .await;
}

/// What the loop shares with its API's use cases (slice 2 step 5): where
/// it serves, the children it hosts and since when it has been quiet, as of
/// its last round, and whether it was asked to stop. Its one-shots are read
/// as they are NOW (askew-glitter): one ends on its own thread, its client
/// told its reply in the same change, so a copy of the last round would
/// still count it for a stop asked at once.
struct Shared {
    index: session_index::SessionIndexes,
    board: daemon_board::Boards,
    state: Mutex<Round>,
    /// The rounds the loop has started, and the last it finished: what a
    /// test-support daemon says of itself (`GetDaemon`'s rounds). No read
    /// waits on them: every projector the kernel registers is folded in
    /// the call that commits a book, before the call is answered, so a read
    /// asked after a write answered sees it.
    started: std::sync::atomic::AtomicU64,
    done: std::sync::atomic::AtomicU64,
    /// Wakes the loop for a round (a drain or a stop asked).
    wake: Arc<tokio::sync::Notify>,
    /// The loop's progress, which `grpc.health.v1` says (heartbeat.rs).
    heartbeat: Arc<crate::heartbeat::Heartbeat>,
    /// Why its start-up catch-up (or its sweep) failed, while no later one
    /// has succeeded (OD-52).
    start_up: Mutex<Option<String>>,
    /// Where a drain's period comes from.
    period: Period,
    /// The read models, asked where each is behind (a standing warning).
    behindness: Vec<Arc<dyn held_projection::Behindness>>,
    /// The daemon's home's ctxloom directory, once it is gone (OD-60, owner
    /// 2026-11-17), looked at each time it is asked.
    home_gone: HomeGone,
}

/// Where [`Shared`] looks for its home: none while it is there.
type HomeGone = Box<dyn Fn() -> Option<String> + Send + Sync>;

/// [`Shared::round`]'s guard: the round state, and its registration as a hold.
struct RoundGuard<'a> {
    guard: std::sync::MutexGuard<'a, Round>,
    _holding: held_projection::holding::Holding,
}

impl std::ops::Deref for RoundGuard<'_> {
    type Target = Round;
    fn deref(&self) -> &Round {
        &self.guard
    }
}

impl std::ops::DerefMut for RoundGuard<'_> {
    fn deref_mut(&mut self) -> &mut Round {
        &mut self.guard
    }
}

#[derive(Default)]
struct Round {
    endpoint: String,
    /// Each hosted child's session id and run root.
    children: Vec<(String, String)>,
    frontends: Vec<u32>,
    quiet_since: Option<Instant>,
    /// Asked to stop; `true` to end what it hosts first.
    stop: Option<bool>,
    /// Asked to drain (OD-54).
    drain: bool,
    /// Its start-up is done.
    up: bool,
    /// The services it probes before it reports ready, and what each came to.
    probes: Vec<daemon_proto::v1::ReadinessProbe>,
    /// On its way out: asked to stop, or its loop ended.
    leaving: bool,
    /// When the drain was first asked.
    drain_at: Option<Instant>,
    /// The drain's deadline: the earliest of the "now + DURATION" its
    /// requests made (`ctxloom daemon stop <duration>`, owner 2026-12-03). None
    /// while no request named one: the configured period from its start.
    drain_ends: Option<Instant>,
}

/// Reads the home config's drain timeout afresh.
type Reader = Box<dyn Fn() -> Option<Duration> + Send + Sync>;

/// Where a drain's period comes from, the first that says: the drain's own
/// request, the home config's `daemon.drain_timeout` (read each time), the
/// daemon's default.
struct Period {
    default: Duration,
    configured: Reader,
}

impl Shared {
    fn new(
        index: session_index::SessionIndexes,
        board: daemon_board::Boards,
        period: Period,
    ) -> Shared {
        Shared {
            index,
            board,
            period,
            state: Mutex::new(Round::default()),
            started: std::sync::atomic::AtomicU64::new(0),
            done: std::sync::atomic::AtomicU64::new(0),
            wake: Arc::new(tokio::sync::Notify::new()),
            heartbeat: Arc::new(crate::heartbeat::Heartbeat::starting()),
            start_up: Mutex::new(None),
            behindness: Vec::new(),
            home_gone: Box::new(|| None),
        }
    }

    /// The same, asking `models` where each is behind.
    fn looking_behind(self, models: Vec<Arc<dyn held_projection::Behindness>>) -> Shared {
        Shared {
            behindness: models,
            ..self
        }
    }

    /// The same, looking at `files`' home for whether it is gone.
    fn watching(self, files: DaemonFiles) -> Shared {
        Shared {
            home_gone: Box::new(move || files.gone_home()),
            ..self
        }
    }

    /// What wakes the loop for a round: a drain, a stop, a child's word.
    fn wake(&self) -> Arc<tokio::sync::Notify> {
        Arc::clone(&self.wake)
    }

    /// The loop begins, its start-up (the catch-up and the sweep) done: from
    /// here its beat is judged by the round's bound, not the start-up's.
    fn loop_begins(&self) {
        self.heartbeat.beat();
    }

    /// A round starts: its number.
    fn round_starts(&self) -> u64 {
        self.heartbeat.beat();
        self.started
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1
    }

    /// The round `round` is done.
    fn round_done(&self, round: u64) {
        self.heartbeat.beat();
        self.done.store(round, std::sync::atomic::Ordering::SeqCst);
    }

    /// The round state, locked. Registered as a hold while it is kept, so a
    /// round held too long is said with its holder.
    fn round(&self) -> RoundGuard<'_> {
        held_projection::blocking_side::refuse_on_worker("daemon-round");
        let guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        RoundGuard {
            guard,
            _holding: held_projection::holding::held("daemon-round"),
        }
    }

    fn serving_at(&self, endpoint: &str) {
        self.round().endpoint = endpoint.to_string();
    }

    /// What the round found it hosts: its children, each its session id
    /// and run root.
    fn tell(&self, children: Vec<(String, String)>, frontends: Vec<u32>, quiet_since: Instant) {
        let mut round = self.round();
        round.children = children;
        round.frontends = frontends;
        round.quiet_since = Some(quiet_since);
    }

    /// Why the start-up failed (OD-52), or none once one succeeded.
    fn start_up_failed_with(&self, why: Option<String>) {
        *self.start_up.lock().unwrap_or_else(PoisonError::into_inner) = why;
    }

    /// The services it probes and what each came to.
    fn probed(&self, report: Vec<daemon_proto::v1::ReadinessProbe>) {
        self.round().probes = report;
    }

    /// Its start-up is done: it serves.
    fn started_up(&self) {
        self.round().up = true;
    }

    /// It starts to leave: its readiness is NOT_SERVING, and its phase is
    /// STOPPING when it is a plain stop or the loop's end (`stopping`), the
    /// DRAINING its drain's request made it otherwise.
    async fn begin_leaving(&self, stopping: bool, readiness: &Readiness) {
        if stopping {
            self.round().leaving = true;
        }
        readiness.leaving().await;
    }

    fn take_stop(&self) -> Option<bool> {
        self.round().stop.take()
    }

    /// How long the drain waits for what it hosts, counted from `began`:
    /// up to its deadline, as the requests made it; with none named, as the
    /// home config says now, else the default.
    fn drain_period(&self, began: Instant) -> Duration {
        let ends = self.round().drain_ends;
        match ends {
            Some(ends) => ends.saturating_duration_since(began),
            None => self.configured_period(),
        }
    }

    /// When the drain was first asked, none before.
    fn drain_began(&self) -> Option<Instant> {
        self.round().drain_at
    }

    /// What is left of the drain at `now`: up to its end, zero once past
    /// (no drain yet counts from `now`).
    fn hand_over_left(&self, now: Instant) -> Duration {
        let began = self.round().drain_at.unwrap_or(now);
        (began + self.drain_period(began)).saturating_duration_since(now)
    }

    /// The home config's drain period now, else the default.
    fn configured_period(&self) -> Duration {
        (self.period.configured)().unwrap_or(self.period.default)
    }

    /// A drain asked at `now` for `within` (none: the configured period):
    /// it ends at "now + within", or at its running deadline if that is
    /// sooner. A later request never lengthens a drain (owner, 2026-12-03,
    /// unsafe-pelvis). The loop reads the period each round and says it.
    fn drain_at(&self, within: Option<Duration>, now: Instant) {
        let configured = self.configured_period();
        let mut round = self.round();
        let asks = now + within.unwrap_or(configured);
        match round.drain_at {
            None => {
                round.drain_at = Some(now);
                round.drain_ends = within.map(|within| now + within);
            }
            Some(began) => {
                let running = round.drain_ends.unwrap_or(began + configured);
                if asks < running {
                    round.drain_ends = Some(asks);
                }
            }
        }
        round.drain = true;
        drop(round);
        self.wake.notify_one();
    }
}

/// What the daemon hosts: its children and the live one-shots, each with its
/// session's name from `index`.
fn hosted_runs(
    children: Vec<(String, String)>,
    one_shots: Vec<(String, String)>,
    index: &session_index::SessionIndex,
) -> Vec<daemon_proto::v1::HostedRun> {
    use daemon_proto::v1::hosted_run::Kind;
    children
        .into_iter()
        .map(|(session, run)| (session, run, Kind::Child))
        .chain(
            one_shots
                .into_iter()
                .map(|(session, run)| (session, run, Kind::OneShot)),
        )
        .map(|(session, run, kind)| {
            let record = index.find_by_id(&session).unwrap_or_default();
            let project = index.project_harp(&record.project_id).unwrap_or_default();
            daemon_proto::v1::HostedRun {
                session: index.name_of(&record),
                harp: record.harp,
                run: format!("projects/{project}/runs/{run}"),
                kind: kind as i32,
            }
        })
        .collect()
}

impl Shared {
    /// The round state if its lock is free; none while it is held.
    fn try_round(&self) -> Option<std::sync::MutexGuard<'_, Round>> {
        held_projection::blocking_side::refuse_on_worker("daemon-round");
        held_projection::holding::patiently(|| match self.state.try_lock() {
            Ok(guard) => Some(guard),
            Err(std::sync::TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        })
    }

    /// The phase the round's flags say.
    fn phase_of(round: &Round) -> daemon_proto::v1::daemon::Phase {
        use daemon_proto::v1::daemon::Phase;
        if round.leaving {
            Phase::Stopping
        } else if round.drain {
            Phase::Draining
        } else if round.up {
            Phase::Serving
        } else {
            Phase::Starting
        }
    }

    /// How long is left of the drain at `now`, from the round's own fields.
    fn hand_over_left_in(&self, round: &Round, now: Instant) -> Duration {
        let began = round.drain_at.unwrap_or(now);
        let period = match round.drain_ends {
            Some(ends) => ends.saturating_duration_since(began),
            None => self.configured_period(),
        };
        (began + period).saturating_duration_since(now)
    }
}

impl daemon_api::Hosting for Shared {
    // Every lock is TAKEN IF FREE: a status read never queues behind a lock
    // the loop or a fold holds (a wedge's stuck holder), and names the one
    // it found held ([`daemon_api::Glance::busy`]).
    fn glance(&self) -> daemon_api::Glance {
        let mut glance = daemon_api::Glance::default();
        let children = match self.try_round() {
            Some(round) => {
                glance.endpoint = round.endpoint.clone();
                glance.frontends = round.frontends.clone();
                glance.idle_seconds = round
                    .quiet_since
                    .map_or(0, |since| since.elapsed().as_secs());
                glance.phase = Self::phase_of(&round) as i32;
                glance.readiness = round.probes.clone();
                glance.draining = round.drain;
                if round.drain {
                    glance.hand_over_seconds = self
                        .hand_over_left_in(&round, Instant::now())
                        .as_secs_f64()
                        .round() as u64;
                }
                Some(round.children.clone())
            }
            None => {
                glance.busy.push("round");
                None
            }
        };
        let one_shots = match self.board.try_board() {
            Some(board) => Some(board.live_runs(runs::RunMode::OneShot)),
            None => {
                glance.busy.push("board");
                None
            }
        };
        match (children, one_shots, self.index.try_index()) {
            (Some(children), Some(one_shots), Some(index)) => {
                glance.hosted = hosted_runs(children, one_shots, &index);
            }
            (_, _, None) => glance.busy.push("index"),
            _ => {}
        }
        let start_up = held_projection::holding::patiently(|| match self.start_up.try_lock() {
            Ok(why) => Some(why.clone()),
            Err(std::sync::TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner().clone()),
            Err(std::sync::TryLockError::WouldBlock) => None,
        });
        match start_up {
            Some(why) => glance.start_up_failed = why,
            None => glance.busy.push("start-up"),
        }
        let mut blind = false;
        for model in &self.behindness {
            match model.try_behind() {
                Some(behind) => glance.behind.extend(behind),
                None => blind = true,
            }
        }
        if blind {
            glance.busy.push("projection");
        }
        glance
    }

    fn endpoint(&self) -> String {
        self.round().endpoint.clone()
    }

    fn hosted(&self) -> Vec<daemon_proto::v1::HostedRun> {
        let children = self.round().children.clone();
        let board = self.board.board();
        let one_shots = board.live_runs(runs::RunMode::OneShot);
        drop(board);
        hosted_runs(children, one_shots, &self.index.index())
    }

    fn frontends(&self) -> Vec<u32> {
        self.round().frontends.clone()
    }

    fn idle_seconds(&self) -> u64 {
        self.round()
            .quiet_since
            .map_or(0, |since| since.elapsed().as_secs())
    }

    fn stop(&self, end_hosted: bool) {
        let mut round = self.round();
        round.leaving = true;
        round.stop = Some(end_hosted || round.stop.unwrap_or(false));
        drop(round);
        // A stop is a round owed at once, not at the poll's end: the daemon
        // is gone, its discovery withdrawn, before the next command looks.
        self.wake.notify_one();
    }

    fn drain(&self, within: Option<Duration>) {
        self.drain_at(within, Instant::now());
    }

    fn hand_over_seconds(&self) -> u64 {
        self.hand_over_left(Instant::now()).as_secs_f64().round() as u64
    }

    fn draining(&self) -> bool {
        self.round().drain
    }

    fn readiness(&self) -> Vec<daemon_proto::v1::ReadinessProbe> {
        self.round().probes.clone()
    }

    fn phase(&self) -> daemon_proto::v1::daemon::Phase {
        Self::phase_of(&self.round())
    }

    fn home_gone(&self) -> Option<String> {
        (self.home_gone)()
    }

    /// Told by a test build alone (the harness's "the daemon's next round
    /// runs", step 10c U13): a plain daemon's status is as it was.
    #[cfg(feature = "test-support")]
    fn rounds(&self) -> u32 {
        u32::try_from(self.done.load(std::sync::atomic::Ordering::SeqCst)).unwrap_or(u32::MAX)
    }

    fn start_up_failed(&self) -> Option<String> {
        self.start_up
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn projections_behind(&self) -> Vec<held_projection::Behind> {
        self.behindness
            .iter()
            .flat_map(|model| model.behind())
            .collect()
    }
}

/// The daemon's listener identity for the loopback addresses its clients
/// dial: the one kept in the data directory, minted when none is kept.
/// The daemon's kept identity, a re-mint said in its log.
fn said_identity(fs: &dyn Fs, home: &Path, say: &Say) -> Result<local_record::TlsIdentity, String> {
    let kept = daemon_identity(fs, home)?;
    if let Some(why) = &kept.reminted {
        said(say, why);
    }
    Ok(kept.identity)
}

fn daemon_identity(fs: &dyn Fs, home: &Path) -> Result<super::key_files::KeptIdentity, String> {
    let names = local_tls::CertNames::dialing(IpAddr::V4(Ipv4Addr::LOCALHOST))
        .with_ip(IpAddr::V6(Ipv6Addr::LOCALHOST));
    super::key_files::load_or_mint_identity(fs, home, &names, std::time::SystemTime::now())
}

/// A session's state, from the run record: its project's lock path is only
/// where a terminal frontend's advisory lock lives.
struct Locks {
    fs: Arc<dyn Fs>,
    home: PathBuf,
    /// Each project's directory, as taskloom names it now.
    dirs: Arc<dyn session_ports::ProjectDirs>,
    board: Arc<dyn super::board_liveness::RunRecord>,
}

impl Locks {
    fn new(
        fs: &Arc<dyn Fs>,
        home: &Path,
        board: Arc<dyn super::board_liveness::RunRecord>,
    ) -> Locks {
        Locks {
            fs: Arc::clone(fs),
            home: home.to_path_buf(),
            dirs: Arc::new(super::project_dirs::RegistryDirs::new(Arc::clone(fs), home)),
            board,
        }
    }
}

impl daemon_api::SessionStates for Locks {
    fn lock(&self, project_id: &str, harp: &str) -> String {
        liveness::LockFiles::new(
            Arc::clone(&self.fs),
            &self.home,
            self.dirs.dir_of(project_id),
        )
        .path(harp)
        .display()
        .to_string()
    }

    fn state(&self, project_id: &str, harp: &str) -> session_index::State {
        use session_ports::{Liveness, LockState};
        let mut live =
            super::board_liveness::BoardLiveness::new(Arc::clone(&self.board), project_id);
        match live.lock_state(harp) {
            LockState::Held => session_index::State::Live,
            LockState::Free => session_index::State::Ended,
            LockState::Unproven => session_index::State::Unknown,
        }
    }
}

/// Fresh project harps, minted as a CLI command's are.
struct FreshHarps;

impl daemon_api::Harps for FreshHarps {
    fn fresh(&self) -> Vec<String> {
        crate::fresh_project_harps()
    }
}

/// How many ask names one ask tries before it fails.
const ASK_NAME_TRIES: usize = 8;

/// Fresh ask names (step 8 U4, Q7): harp-names' two-word mints, as a
/// task's id (`tidy-wren`); the daemon prefixes `ask-`.
struct FreshAskNames;

impl daemon_api::AskNames for FreshAskNames {
    fn fresh(&self) -> Vec<String> {
        use ports::Mint as _;
        (0..ASK_NAME_TRIES)
            .map(|_| harp_names::HarpNames.mint())
            .collect()
    }
}

/// Why the daemon exits at this tick, by what its files say: its
/// single-instance lock file is no longer the one it holds (`held`), its
/// home's ctxloom directory is gone (OD-60), or its discovery file is not
/// its own advertisement (`own`); none while all are as it left them.
fn why_it_exits(files: &DaemonFiles, own: &Discovery, held: &Instance) -> Option<&'static str> {
    if !files.still_holds(held) {
        return Some("the single-instance lock file was replaced or removed: exiting");
    }
    // Its home deleted (OD-60): the lock may be elsewhere (the account's,
    // while `CTXLOOM_DATA_DIR` names another home), so the home says it itself.
    if files.home_gone() {
        return Some("the daemon's home was removed: exiting");
    }
    match advertised(own, files.discovery().as_ref()) {
        Advertised::Ours => None,
        // Removed (owner, 2026-11-17): never advertised again, since a
        // daemon makes nothing in its home once started, and a home being
        // deleted is emptied depth-first while it is still there. The next
        // client starts a fresh daemon.
        Advertised::Gone => Some("the discovery file was removed: exiting"),
        Advertised::Replaced => Some("another daemon's discovery replaced this one's: exiting"),
    }
}

/// What a serving daemon's discovery file says of it, at a tick.
#[derive(Debug, PartialEq, Eq)]
enum Advertised {
    /// Its own advertisement: nothing to do.
    Ours,
    /// None (removed, or its home's directory removed): it exits, and makes
    /// nothing in its home again (owner, 2026-11-17).
    Gone,
    /// Another daemon's: it lost the single-instance lock (its lock file was replaced),
    /// so it exits.
    Replaced,
}

/// What `found` (the file now) is to the daemon that advertised `own`.
fn advertised(own: &Discovery, found: Option<&Discovery>) -> Advertised {
    match found {
        None => Advertised::Gone,
        Some(found) if found == own => Advertised::Ours,
        Some(_) => Advertised::Replaced,
    }
}

/// A child's plan: its project's dry run, as a ctxloom process in that
/// project would make it (`child_plan`).
struct Plans {
    home: PathBuf,
    temp: PathBuf,
    /// The user's own home (the account's): her git configuration's.
    user_home: Option<PathBuf>,
}

impl ChildPlans for Plans {
    fn preview(
        &self,
        engine: &str,
        agent: &str,
        project_dir: &str,
        env: &BTreeMap<String, String>,
        trusted: bool,
    ) -> Result<library_application::Previewed, String> {
        super::child_plan(
            &self.home,
            &self.temp,
            engine,
            agent,
            project_dir,
            env,
            trusted,
        )
    }

    fn git_user(
        &self,
        project_dir: &str,
        env: &BTreeMap<String, String>,
    ) -> Option<run_ports::GitUser> {
        super::child_git_user(&self.temp, self.user_home.as_deref(), project_dir, env)
    }
}

/// The write a distill run's recorded answer is due, made by the daemon's
/// own API for the effect that hosts the run. A write whose outcome could not
/// be recorded is said, and not made again: the run's watchers are told what
/// it came to by the record alone.
struct DistillWrites {
    calls: Arc<dyn daemon_api::Calls>,
    say: Say,
}

impl daemon_application::Distilling for DistillWrites {
    fn write(&self, due: run_control::DistillDue) -> run_ports::BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            if let Err(error) = self.calls.write_distilled(due).await {
                said(
                    &self.say,
                    &format!("a distill's write not recorded: {error:?}"),
                );
            }
            Ok(())
        })
    }
}

/// What hosts a session's titler: the daemon API's one-shot for it, run as
/// the agent the project's config names for titling, in what the titled
/// session's own launch handed over. The daemon's OWN process environment is
/// never a titler's: it is scrubbed on purpose (`DAEMON_ENV`).
struct TitleHostings {
    calls: Arc<dyn daemon_api::Calls>,
}

impl daemon_application::TitleHosting for TitleHostings {
    fn host_request(
        &self,
        owed: &daemon_board::TitleOwed,
        handed: &daemon_application::ChildInputs,
    ) -> daemon_application::TitleHost {
        self.calls.title_request(owed, handed)
    }
}

/// The system's wall clock, which a titler's backoff is measured on.
struct SystemClock;

impl daemon_application::WallClock for SystemClock {
    fn now(&self) -> angzarr_embedded::Timestamp {
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        angzarr_embedded::Timestamp {
            seconds: i64::try_from(since.as_secs()).unwrap_or(i64::MAX),
            nanos: i32::try_from(since.subsec_nanos()).unwrap_or(0),
        }
    }
}

/// A child's session directory in its project, in the ctxloom home:
/// `session-files`'.
struct Homes {
    fs: Arc<dyn Fs>,
    home: PathBuf,
    /// Each project's directory, as taskloom names it now.
    dirs: Arc<dyn session_ports::ProjectDirs>,
}

impl Homes {
    fn new(fs: &Arc<dyn Fs>, home: &Path) -> Homes {
        Homes {
            fs: Arc::clone(fs),
            home: home.to_path_buf(),
            dirs: Arc::new(super::project_dirs::RegistryDirs::new(Arc::clone(fs), home)),
        }
    }
}

impl ChildHomes for Homes {
    fn records(&self, project_id: &str) -> Box<dyn SessionRecords> {
        Box::new(SessionDirs::new(
            Arc::clone(&self.fs),
            self.home.clone(),
            self.dirs.dir_of(project_id),
        ))
    }
}

/// A child's project's workspaces: worktree-git's, its checkouts under
/// ctxloom's home (`isolation_ports::worktrees_root`).
struct Workspaces {
    fs: Arc<dyn Fs>,
    home: PathBuf,
    env: Arc<process_env::EnvSnapshot>,
    /// Each project's directory, as taskloom names it now.
    dirs: Arc<dyn session_ports::ProjectDirs>,
}

impl daemon_application::ChildWorkspaces for Workspaces {
    fn of(
        &self,
        project_id: &str,
        project_dir: &str,
        env: Option<&BTreeMap<String, String>>,
    ) -> Arc<dyn isolation_ports::Workspaces + Send + Sync> {
        // Its git in the launcher's environment (her `GIT_*`, her ssh
        // agent), as her git identity is asked; a sweep's in the daemon's.
        let env = match env {
            Some(env) => Arc::new(process_env::EnvSnapshot::from_parts(
                self.env.flavor(),
                Ok(PathBuf::from(project_dir)),
                self.env.temp_dir().to_path_buf(),
                env.iter()
                    .map(|(name, value)| (name.into(), value.into()))
                    .collect::<Vec<(std::ffi::OsString, std::ffi::OsString)>>(),
            )),
            None => Arc::clone(&self.env),
        };
        let dir = self.dirs.dir_of(project_id);
        Arc::new(worktree_git::GitWorkspaces::new(
            Arc::clone(&self.fs),
            &self.home,
            &dir,
            Some(isolation_ports::worktrees_root(&self.home, &dir)),
            env,
        ))
    }
}

/// Each child's observations pumped from a thread of its own, each handed
/// to the child's recording as it is said: the run's and the session's facts
/// are written by the thread that heard them, so nothing waits in memory for
/// the loop to take up.
struct Pumps {
    /// The loop's runtime: what records a fact is async, driven from the
    /// pump's thread.
    runtime: tokio::runtime::Handle,
    /// The loop's wake: a fact recorded is a round owed, whether or not
    /// anything else commits or is asked.
    wake: Arc<tokio::sync::Notify>,
    say: Say,
    /// Each pump thread registers here for as long as it holds a recording
    /// (and so the store): the exit waits for them before it closes the store.
    holders: daemon_api::Holders,
}

impl Pumps {
    fn new(
        runtime: tokio::runtime::Handle,
        wake: Arc<tokio::sync::Notify>,
        say: Say,
        holders: daemon_api::Holders,
    ) -> Pumps {
        Pumps {
            runtime,
            wake,
            say,
            holders,
        }
    }
}

impl Ears for Pumps {
    fn listen(
        &self,
        _run: String,
        observations: Box<dyn Iterator<Item = ChildObservation> + Send>,
        recording: Box<dyn daemon_application::Recording>,
    ) {
        let runtime = self.runtime.clone();
        let wake = Arc::clone(&self.wake);
        let say = Arc::clone(&self.say);
        let held = self.holders.hold();
        let spawned = std::thread::Builder::new()
            .name("ctxloom-pump".to_string())
            // It drives the recording's writes, as every other thread that
            // writes the store does.
            .stack_size(ctxloom_compose::frontend::SESSION_STACK)
            .spawn(move || {
                for observation in observations {
                    if let Some(line) = runtime.block_on(recording.record(observation)) {
                        said(&say, &line);
                    }
                    wake.notify_one();
                }
                // What it held is let go before its registration is.
                drop(recording);
                drop(held);
            });
        if let Err(e) = spawned {
            said(&self.say, &format!("no thread for a child's pump: {e}"));
        }
    }
}

/// How long the exit waits for the store's detached holders (the pumps of
/// the children it hosted, the watch streams' tasks) to let go.
const HOLDERS_END_WAIT: Duration = Duration::from_secs(10);

/// End what holds the store past the listener's stop, and wait for it, said
/// when something outlasts the wait: a holder left is the close's error.
async fn holders_ended(holders: &daemon_api::Holders, say: &Say) {
    if tokio::time::timeout(HOLDERS_END_WAIT, holders.end())
        .await
        .is_err()
    {
        said(
            say,
            &format!(
                "{} holders of the store did not end in time",
                holders.open()
            ),
        );
    }
}

#[cfg(test)]
#[path = "serve.test.rs"]
mod tests;

#[cfg(test)]
#[path = "serve_run.test.rs"]
mod run_tests;

#[cfg(test)]
#[path = "container_child.test.rs"]
mod container_child_tests;
