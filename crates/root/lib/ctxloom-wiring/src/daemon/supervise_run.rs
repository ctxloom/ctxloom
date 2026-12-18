//! `daemon supervise` over the real thing: the supervisor lock, the child process, the
//! server's health and the signals of the machine. The decisions are
//! [`supervise::run`]'s; this hands it its means.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ctxloom_compose::daemon::files::{DaemonFiles, Unheld};
use ctxloom_compose::daemon::{self, Health};
use run_ports::GiveUp;

use super::broker::{BrokerMeans, Guard};
use super::broker_run::{broker_means, sibling_of, Real};
use super::pid;
use super::supervise::{self, classify, Ended, Exited, Means, Misread, Phase, Seen, Server};

/// How long the supervisor waits for the supervisor lock another still holds
/// (an older supervisor letting go as it ends).
pub(crate) const LOCK_WAIT: Duration = Duration::from_secs(5);

/// Why supervision could not begin.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Unsupervised {
    /// Another supervisor holds the supervisor lock.
    Held { lock: String },
    /// The lock could not be taken, or the pids not recorded.
    Failed(String),
}

/// The server child process.
struct ServerChild {
    child: Child,
}

impl Server for ServerChild {
    fn id(&self) -> u32 {
        self.child.id()
    }

    fn exited(&mut self) -> Option<Exited> {
        let status = self.child.try_wait().ok().flatten()?;
        Some(classify(status.code(), &status.to_string()))
    }
}

/// How the server is started: the command, its arguments after `daemon`.
pub(crate) struct Start {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// The stamp of the build that is supervised (the server is this
    /// executable), which a give-up record names.
    pub stamp: String,
}

/// What the machine gives the supervisor of time and of what it sees of its
/// server; a test hands in its own.
pub(crate) struct Time<'a> {
    pub wait: &'a dyn Fn(Duration),
    pub now: &'a dyn Fn() -> Duration,
    /// The wall clock, in whole seconds since the Unix epoch: when a give-up
    /// is recorded as having happened.
    pub wall: &'a dyn Fn() -> i64,
    /// The health and phase of the server with this pid.
    pub look: &'a dyn Fn(u32) -> Seen,
    /// The per-thread capture of the server with this pid, taken before a
    /// wedged one is killed.
    pub capture: &'a dyn Fn(u32) -> Vec<String>,
    /// The broker kept up beside the server, when the home runs one.
    pub broker: Option<&'a BrokerMeans<'a>>,
}

/// The server's health and phase as `files`' discovery file names them for
/// the server with this pid; a discovery of another process's is no answer.
fn seen(files: &DaemonFiles, server: u32) -> Seen {
    seen_by(files, server, &daemon::health_within)
}

/// [`seen`], the health asked by `ask` (within the time it is given).
fn seen_by(
    files: &DaemonFiles,
    server: u32,
    ask: &dyn Fn(&run_ports::Discovery, Duration) -> Health,
) -> Seen {
    let advertised = files.discovery();
    let Some(found) = advertised.as_ref().filter(|found| found.pid == server) else {
        // No advertisement at all is a server that withdrew it (it does so
        // only as it exits); another process's is no answer.
        let phase = advertised.is_none().then_some(Phase::Withdrawn);
        return Seen {
            health: Health::Down,
            phase,
        };
    };
    let health = ask(found, daemon::SUPERVISED_HEALTH_WAIT);
    let phase = match health {
        Health::Down => None,
        _ => daemon::status_of(found).and_then(|status| phase_of(status.phase)),
    };
    Seen { health, phase }
}

/// The supervisor's phase for the daemon's.
fn phase_of(phase: i32) -> Option<Phase> {
    use daemon_proto::v1::daemon::Phase as Wire;
    match Wire::try_from(phase) {
        Ok(Wire::Starting) => Some(Phase::Starting),
        Ok(Wire::Serving) => Some(Phase::Serving),
        Ok(Wire::Draining | Wire::Stopping) => Some(Phase::Leaving),
        Ok(Wire::Unspecified) | Err(_) => None,
    }
}

/// A line of the supervisor in the log (its stderr, which is the log).
pub(super) fn said(line: &str) {
    let _ = ctxloom_presentation::write_log_line(
        &mut std::io::stderr(),
        &format!("supervisor: {line}"),
    );
}

/// Supervise the server `start` names, under the supervisor lock of `files`
/// (waited for `lock_wait`; the server takes the single-instance lock
/// itself), until supervision ends; `stop` is raised
/// by the signal that asks the supervisor to stop, and `configured` says
/// whether the home config reads, before every start. With `time.broker`,
/// that child is up before the server and ended after it.
pub(crate) fn supervise(
    files: &DaemonFiles,
    start: &Start,
    stop: &AtomicBool,
    time: &Time<'_>,
    lock_wait: Duration,
    lifeline: Option<&Path>,
    configured: &dyn Fn() -> Result<(), Misread>,
) -> Result<Ended, Unsupervised> {
    let _lock = files.take_supervision(lock_wait).map_err(|e| match e {
        Unheld::Held { lock } => Unsupervised::Held { lock },
        Unheld::Failed {
            ext_err_txt: why, ..
        } => Unsupervised::Failed(why),
    })?;
    files.record_supervisor(std::process::id()).map_err(|e| {
        Unsupervised::Failed(format!("the supervisor's pid cannot be recorded: {e}"))
    })?;
    said(&format!("supervising: pid {}", std::process::id()));
    let spawn = || -> Result<Box<dyn Server + '_>, String> {
        let child = Command::new(&start.program)
            .args(&start.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(Box::new(ServerChild { child }))
    };
    // The test that started this supervisor, gone (its lifeline cut), is a
    // stop: its server and it end together, never restarted.
    let asked =
        || stop.load(Ordering::SeqCst) || lifeline.is_some_and(|line| files.lifeline_cut(line));
    let terminate = |server: u32| pid::signal("-TERM", server);
    let kill = |server: u32| pid::signal("-KILL", server);
    let replaced = || {
        std::env::current_exe().is_ok_and(|exe| daemon::replaced_at_its_path(exe.clone()) != exe)
    };
    let record = |server: Option<u32>| {
        let _ = files.record_server(server);
    };
    let served = |server: u32| files.served_by() == Some(server);
    let guard = time.broker.map(Guard::begin);
    let wait = |span: Duration| match &guard {
        Some(guard) => guard.wait(span),
        None => (time.wait)(span),
    };
    let ended = supervise::run(&Means {
        configured,
        spawn: &spawn,
        look: time.look,
        wait: &wait,
        now: time.now,
        asked_to_stop: &asked,
        terminate: &terminate,
        kill: &kill,
        capture: time.capture,
        replaced: &replaced,
        record: &record,
        served: &served,
        say: &said,
    });
    if let Some(guard) = &guard {
        guard.end();
    }
    said(&format!("supervision ended: {ended:?}"));
    // Only a loop is remembered. A first server that never served is not: one
    // death at the start (a kill, an out-of-memory) is retried by the next
    // client, and a record would turn it into a refusal until a human steps
    // in (the killed-first-start scenarios converge on that retry).
    if let Ended::CrashLoop(why) = &ended {
        gave_up(files, &start.stamp, (time.wall)(), why);
    }
    files.clear_supervisor(std::process::id());
    Ok(ended)
}

/// Remember that this build's supervisor gave up, so no client starts it
/// again until a human does (`daemon start`): the record is the one thing
/// that stops the next client's autostart, so a record that cannot be
/// written is said in the log, where the supervisor says all it does.
fn gave_up(files: &DaemonFiles, stamp: &str, at_unix_seconds: i64, why: &str) {
    let record = GiveUp {
        stamp: stamp.to_string(),
        at_unix_seconds,
        why: why.to_string(),
    };
    if let Err(e) = files.record_give_up(&record) {
        said(&format!("the give-up could not be recorded: {e}"));
    }
}

/// The machine's wall clock, whole seconds since the Unix epoch (zero before
/// it).
pub(crate) fn machine_wall() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_secs()).ok())
        .unwrap_or_default()
}

/// A home config's refusal, captured for the supervisor.
fn misread(error: library_application::AppError) -> Misread {
    Misread(coded_diagnostic::Report::of(&error))
}

/// The machine's time: sleeps, and a clock from when it was made.
pub(crate) fn machine_time(started: Instant) -> impl Fn() -> Duration {
    move || started.elapsed()
}

/// Wait for the first of `signals`, and raise `flag`.
pub(crate) async fn hear_stop(mut signals: os::Signals, flag: Arc<AtomicBool>) {
    let heard = signals.recv().await;
    said(&format!("{heard}: asked to stop"));
    flag.store(true, Ordering::SeqCst);
}

/// A stop flag raised by SIGTERM or SIGINT, heard on a runtime of its own
/// that lives as long as the returned runtime.
pub(crate) fn stop_on_signal(
    os: &dyn os::Os,
) -> Result<(Arc<AtomicBool>, tokio::runtime::Runtime), String> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    let flag = Arc::new(AtomicBool::new(false));
    let signals = {
        let _entered = runtime.enter();
        os.signals(&[os::Signal::Terminate, os::Signal::Interrupt])
            .map_err(|e| e.to_string())?
    };
    runtime.spawn(hear_stop(signals, Arc::clone(&flag)));
    Ok((flag, runtime))
}

/// The refusal of a supervisor that found the lock held.
fn held(lock: String) -> ctxloom_cli::Failure {
    ctxloom_cli::Failure::of(ctxloom_compose::LibError::DaemonInstanceHeld { lock })
}

/// The lifeline of the test that started this supervisor
/// (`CTXLOOM_TEST_LIFELINE`); a plain build has none.
#[cfg(feature = "test-support")]
fn lifeline(env: &process_env::EnvSnapshot) -> Option<PathBuf> {
    env.non_empty(run_ports::LIFELINE_VARIABLE)
        .map(PathBuf::from)
}

#[cfg(not(feature = "test-support"))]
fn lifeline(_: &process_env::EnvSnapshot) -> Option<PathBuf> {
    None
}

/// `daemon supervise`: supervise this home's server until supervision ends.
/// `idle_seconds` is handed on to the server, which exits clean after it
/// when idle.
pub(crate) fn command(
    env: &Arc<process_env::EnvSnapshot>,
    stamp: &str,
    idle_seconds: Option<u64>,
) -> Result<cli_support::Exit, ctxloom_cli::Failure> {
    use ctxloom_compose::{LibError, Wiring};
    let home = daemon::daemon_home(env).ok_or_else(|| {
        daemon::failed(LibError::NoHome {
            variable: run_ports::DATA_DIR_VARIABLE.to_string(),
        })
    })?;
    daemon::refuse_real_home(env, &home).map_err(daemon::failed)?;
    let wiring =
        Wiring::at(Arc::clone(env), home.clone()).with_user_home(daemon::account_home(env));
    let files = daemon::files_of(&wiring);
    let program = std::env::current_exe().map_err(|e| {
        daemon::failed(LibError::NoRuntime {
            detail: format!("the executable cannot be named: {e}"),
        })
    })?;
    let mut args: Vec<String> = ["daemon", "serve"].map(str::to_string).into();
    if let Some(idle) = idle_seconds {
        args.extend(["--idle-seconds".to_string(), idle.to_string()]);
    }
    let (stop, _runtime) = stop_on_signal(wiring.fs().os())
        .map_err(|detail| daemon::failed(LibError::NoRuntime { detail }))?;
    let started = Instant::now();
    let now = machine_time(started);
    let fs = wiring.fs();
    let look = |server: u32| seen(&files, server);
    let capture = |server: u32| {
        super::stacks::capture(
            fs.as_ref(),
            Path::new("/proc"),
            server,
            super::stacks::LIMITS,
            &|| std::thread::sleep(super::stacks::PAUSE),
        )
    };
    let configured = || daemon::home_config(&fs, &home).map(drop).map_err(misread);
    let broker_on = daemon::home_config(&fs, &home).is_ok_and(|config| config.broker_on());
    let start = Start {
        program: program.clone(),
        args,
        stamp: daemon::own_stamp(env, stamp).to_string(),
    };
    // The broker's means are made whether or not the switch is on; they run
    // nothing until the watch is begun, which only a home that says `on` does.
    let real = Real::new(&files, sibling_of(&program));
    let asked = || stop.load(Ordering::SeqCst);
    broker_means!(real, &asked => broker);
    let ended = supervise(
        &files,
        &start,
        &stop,
        &Time {
            wait: &std::thread::sleep,
            now: &now,
            wall: &machine_wall,
            look: &look,
            capture: &capture,
            broker: broker_on.then_some(&broker),
        },
        LOCK_WAIT,
        lifeline(env).as_deref(),
        &configured,
    );
    match ended {
        Ok(Ended::Clean | Ended::Stopped | Ended::Replaced) => Ok(cli_support::Exit::OK),
        // A decline (its class's exit), which the spawner reads as another
        // daemon to wait for.
        Ok(Ended::Held) => Err(held(daemon::instance_lock(&wiring).display().to_string())),
        Err(Unsupervised::Held { lock }) => Err(held(lock)),
        Ok(Ended::NeverServed(why)) => Err(daemon::failed(LibError::NoRuntime {
            detail: format!("the daemon's first server never served, supervision stopped: {why}"),
        })),
        Ok(Ended::CrashLoop(why)) => Err(daemon::failed(LibError::NoRuntime {
            detail: format!("the daemon crashed too often, supervision stopped: {why}"),
        })),
        Ok(Ended::Misconfigured(Misread(cause))) => {
            Err(daemon::failed(daemon::config_unreadable(&home, cause)))
        }
        Err(Unsupervised::Failed(detail)) => Err(daemon::failed(LibError::NoRuntime { detail })),
    }
}

#[cfg(test)]
#[path = "supervise_run.test.rs"]
mod tests;
