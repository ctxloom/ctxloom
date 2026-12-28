//! The supervisor: a small process that keeps two programs, the bus (nats-server) and the daemon, and nothing else.
//!
//! What is decided is in the `supervisor` crate; this is the real thing under it: the clock, the processes, the lock that
//! lets only one supervisor keep a home, the signals and the mark of a stop on purpose.
//!
//! A supervisor that is killed leaves both programs running. The next one finds them by their locks and their process
//! identity (number and start time) and takes them over. A stop on purpose (`daemon stop`) writes the mark first and
//! signals after, so that a stop that crosses a crash is seen as a stop: nothing comes back.
//!
//! What if the supervisor is killed here (K), what if a stop comes here (S), at each step. A program's own steps are in
//! [`kept`]; "named" is a moment that a test kills or holds at.
//!
//! | step | K | S |
//! |---|---|---|
//! | the lock taken (`supervisor-locked`) | it is free again; nothing was started | refused: "a supervisor is starting" |
//! | the signals stand, the old mark is removed | as above | as above: it has no record to be found by |
//! | the record written (`supervisor-recorded`) | the record names a dead process; the programs, if any, are found by the next | the signal is held by the handler; the supervisor stops once it keeps |
//! | a program is adopted | nothing changed | the stop is seen before the next program step |
//! | a program is started (kept's steps) | none, or the program with its record | the supervisor ends it with the rest |
//! | a program ended unasked, waits to start again | nothing runs of it; the next supervisor starts it | the wait ends at once |
//! | the stop is asked, programs are ended in reverse order | the mark stands, the lock is free: `daemon stop` ends what is left | a second stop signals again; the first is not undone |
//! | the record is removed, the lock let go | free | nothing to stop |
//! | `daemon stop` after the mark, before the signal | the mark stands: the supervisor ends at its next step; `daemon stop` again signals at once | |
//! | `daemon stop` finds no live supervisor | | it ends what the supervisor left, under the lock, so none can start meanwhile |

mod kept;
mod process;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use crate::seams::Seams;
use file_lock::lock_within;
use file_system::{Fs, Perms};
use futures::future::BoxFuture;
use supervisor::{Event, Program, Report, Settings, StopAsked, Stopper, Supervisor};
use tokio::signal::unix::{signal, SignalKind};
use worker_bus::{Bus, BusError, Expected, KeyFile, Pings};
use worker_host::Places;
use worker_ports::{Moment, Moments};

pub use kept::Kept;
pub use process::{hold, identity_of, lives, read_record, write_record};

/// Reached once the supervisor holds its lock, before anything else is done.
pub const LOCKED: Moment = Moment::new("supervisor-locked");
/// Reached once the supervisor's record stands: from here a stop finds it.
pub const RECORDED: Moment = Moment::new("supervisor-recorded");

/// A stop is asked by a signal (`stopper`), or has been written as a mark that a signal may not have followed yet.
struct Asked {
    stopper: Stopper,
    fs: Arc<dyn Fs>,
    mark: PathBuf,
}

impl StopAsked for Asked {
    fn asked(&self) -> bool {
        self.stopper.asked() || self.fs.exists(&self.mark).unwrap_or(false)
    }

    fn arrives(&self) -> BoxFuture<'_, ()> {
        self.stopper.arrives()
    }
}

/// A message of an error, in the words of the crate that made it.
struct Words<'a>(&'a BusError);

impl std::fmt::Display for Words<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        coded_diagnostic::catalog::render(worker_bus::EN_US.1, self.0, f)
    }
}

/// What the supervisor tells goes to its own standard error, a line each; no key is ever in one.
struct Lines;

impl Report for Lines {
    fn said(&self, event: Event) {
        let line = match event {
            Event::Adopted { program } => format!("{program}: found running, taken over"),
            Event::Started { program } => format!("{program}: started"),
            Event::Ended { program, next } => {
                format!(
                    "{program}: ended, started again at {}s",
                    next.since_epoch().as_secs()
                )
            }
            Event::CannotStart { program, why, next } => format!(
                "{program}: cannot be started, will be tried again at {}s: {why}",
                next.since_epoch().as_secs()
            ),
            Event::Stopping => "stopping".to_string(),
            Event::Stopped { program } => format!("{program}: stopped"),
        };
        eprintln!("supervisor: {line}");
    }
}

/// The two programs: the bus first (the daemon needs it), then the daemon.
fn programs(
    fs: &Arc<dyn Fs>,
    places: &Places,
    nats_server: &Path,
    expected: Expected,
    moments: &Arc<dyn Moments>,
) -> Vec<Box<dyn supervisor::Program>> {
    let keys = Arc::new(KeyFile::new(Arc::clone(fs), &places.bus_key()));
    let bus = Arc::new(Bus::new(
        Arc::clone(fs),
        nats_server,
        &places.bus_dir(),
        keys,
        Pings::default(),
        expected,
    ));
    let prepare_bus: kept::Prepare = Box::new(move || {
        let launch = bus.prepare().map_err(|e| Words(&e).to_string())?;
        let mut command = Command::new(&launch.program);
        command.args(&launch.args);
        Ok(command)
    });
    let data = places.root().to_path_buf();
    let prepare_daemon: kept::Prepare = Box::new(move || {
        let program = std::env::current_exe().map_err(|e| format!("its program: {e}"))?;
        let mut command = Command::new(program);
        command.args(["daemon", "serve", "--data"]).arg(&data);
        Ok(command)
    });
    vec![
        Box::new(Kept::new(
            "bus",
            Arc::clone(fs),
            places.kept("bus"),
            prepare_bus,
            Arc::clone(moments),
        )),
        Box::new(Kept::new(
            "daemon",
            Arc::clone(fs),
            places.kept("daemon"),
            prepare_daemon,
            Arc::clone(moments),
        )),
    ]
}

/// Sets the stopper when the program is told to end.
fn stop_on_signals(stopper_for: Arc<Asked>) -> std::io::Result<()> {
    let mut term = signal(SignalKind::terminate())?;
    let mut int = signal(SignalKind::interrupt())?;
    tokio::spawn(async move {
        tokio::select! {
            _ = term.recv() => {}
            _ = int.recv() => {}
        }
        stopper_for.stopper.ask();
    });
    Ok(())
}

/// The waits: the supervisor's own unless given (in milliseconds).
pub fn settings(first: Option<u64>, longest: Option<u64>, well: Option<u64>) -> Settings {
    let mut settings = Settings::default();
    let ms = Duration::from_millis;
    settings.patience.first = first.map_or(settings.patience.first, ms);
    settings.patience.longest = longest.map_or(settings.patience.longest, ms);
    settings.well = well.map_or(settings.well, ms);
    settings
}

/// What `supervise` came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It kept this home until a stop.
    Kept,
    /// Another supervisor keeps this home already.
    AnotherKeeps,
}

/// Keeps the home at `data`: the bus run from `nats_server`, and the daemon. Returns after a stop on purpose.
pub async fn run(
    fs: Arc<dyn Fs>,
    places: &Places,
    nats_server: &Path,
    seams: &Seams,
    settings: Settings,
) -> Result<Outcome, String> {
    // Only one supervisor keeps a home: the lock is held for as long as this process lives, and is free when it dies.
    let Ok(_lock) = lock_within(fs.as_ref(), &places.supervisor_lock(), Duration::ZERO) else {
        return Ok(Outcome::AnotherKeeps);
    };
    seams.moments.reached(LOCKED);
    // The handlers stand before the record does: a stop finds the supervisor only by its record, and a signal that came
    // before a handler would end the supervisor by the signal's own default, leaving what it keeps behind.
    let asked = Arc::new(Asked {
        stopper: Stopper::new(),
        fs: Arc::clone(&fs),
        mark: places.stop_mark(),
    });
    stop_on_signals(Arc::clone(&asked)).map_err(|e| format!("the signals: {e}"))?;
    // A stop that was asked of an earlier supervisor is over: this one was started on purpose.
    let _ = fs.remove_file(&places.stop_mark());
    let me = identity_of(&fs, std::process::id())
        .ok_or("this process cannot be told apart from another")?;
    write_record(fs.as_ref(), &places.supervisor_record(), &me)
        .map_err(|e| format!("its record: {e}"))?;
    seams.moments.reached(RECORDED);
    // The supervisor keeps processes alive: its waits are the machine's time, never the clock that a scenario moves (a daemon that was
    // killed is started again whatever the scenario's clock says).
    Supervisor::new(Arc::new(worker_host::SystemClock), settings)
        .run(
            programs(&fs, places, nats_server, seams.nats.clone(), &seams.moments),
            asked.as_ref(),
            &Lines,
        )
        .await;
    let _ = fs.remove_file(&places.supervisor_record());
    Ok(Outcome::Kept)
}

/// What `daemon stop` came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Stopped {
    /// A supervisor was asked and has ended, or what a supervisor that was gone had left was ended: nothing of the home runs.
    Ended,
    /// Nothing kept this home and nothing of it was left.
    NothingRunning,
}

/// Whether anything of the home runs: a supervisor (its record names a process that lives, or its lock is held), or a daemon or a bus
/// that a supervisor that is gone left.
pub fn something_runs(fs: &Arc<dyn Fs>, places: &Places) -> bool {
    let lives_in = |path: &std::path::Path| {
        read_record(fs.as_ref(), path).is_some_and(|who| hold(fs, &who).is_some())
    };
    lives_in(&places.supervisor_record())
        || lives_in(&places.kept("daemon").record)
        || lives_in(&places.kept("bus").record)
        || lock_within(fs.as_ref(), &places.supervisor_lock(), Duration::ZERO).is_err()
}

/// How long a stop waits for the supervisor to end what it keeps: past the time it gives each program.
const STOP_WAITS: Duration = Duration::from_secs(60);

/// How long a program that a stop finds with no supervisor over it is asked to end before it is made to.
const LEFT_ASKED: Duration = Duration::from_secs(10);

/// Stops the supervisor of the home at `data`, and with it the daemon and the bus: the mark first, the signal after, and a
/// wait until its lock is free. The lock then held, no supervisor can start and what a supervisor that ended by a crash
/// left running (the daemon, the bus: the reverse of the order they started in) is ended here, so that "ended" is said
/// of the home and not of a supervisor alone. With no supervisor and nothing left, nothing runs.
pub async fn stop(fs: &Arc<dyn Fs>, places: &Places) -> Result<Stopped, String> {
    let asked =
        read_record(fs.as_ref(), &places.supervisor_record()).and_then(|who| hold(fs, &who));
    let lock = places.supervisor_lock();
    let held = match &asked {
        Some(supervisor) => {
            fs.write_atomic(
                &places.stop_mark(),
                b"stop\n",
                Perms::Exact(os::Mode::PRIVATE_FILE),
            )
            .map_err(|e| format!("the mark of the stop: {e}"))?;
            supervisor
                .terminate()
                .map_err(|e| format!("the signal: {e}"))?;
            // The supervisor lets go of its lock last, when what it kept has ended: with the lock taken, it does nothing more.
            lock_within(fs.as_ref(), &lock, STOP_WAITS)
                .map_err(|e| format!("the supervisor did not end: {e}"))?
        }
        // Held and no record: a supervisor that is starting (its record stands once its signals do). It is not a
        // supervisor to stop yet, and not nothing: this stop says so rather than leave it to run on.
        None => lock_within(fs.as_ref(), &lock, Duration::ZERO)
            .map_err(|_| "a supervisor is starting; stop it once it has started".to_string())?,
    };
    let mut ended_any = asked.is_some();
    for left in [places.kept("daemon"), places.kept("bus")] {
        if let Some(mut running) = Kept::leftover(Arc::clone(fs), left).adopt() {
            running.end(LEFT_ASKED).await;
            ended_any = true;
        }
    }
    drop(held);
    Ok(match ended_any {
        true => Stopped::Ended,
        false => Stopped::NothingRunning,
    })
}
