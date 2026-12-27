//! The supervisor: a small process that keeps two programs, the bus (nats-server) and the daemon, and nothing else.
//!
//! What is decided is in the `supervisor` crate; this is the real thing under it: the clock, the processes, the lock that
//! lets only one supervisor keep a home, the signals and the mark of a stop on purpose.
//!
//! A supervisor that is killed leaves both programs running. The next one finds them by their locks and their process
//! identity (number and start time) and takes them over. A stop on purpose (`daemon stop`) writes the mark first and
//! signals after, so that a stop that crosses a crash is seen as a stop: nothing comes back.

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
use seat_bus::{Bus, BusError, KeyFile, Pings};
use seat_host::Places;
use seat_ports::{Moment, Moments};
use supervisor::{Event, Report, Settings, StopAsked, Stopper, Supervisor};
use tokio::signal::unix::{signal, SignalKind};

pub use kept::Kept;
pub use process::{identity_of, lives, read_record, signal as signal_process, write_record};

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
        coded_diagnostic::catalog::render(seat_bus::EN_US.1, self.0, f)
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
    moments: &Arc<dyn Moments>,
) -> Vec<Box<dyn supervisor::Program>> {
    let keys = Arc::new(KeyFile::new(Arc::clone(fs), &places.bus_key()));
    let bus = Arc::new(Bus::new(
        Arc::clone(fs),
        nats_server,
        &places.bus_dir(),
        keys,
        Pings::default(),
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
    // A stop that was asked of an earlier supervisor is over: this one was started on purpose.
    let _ = fs.remove_file(&places.stop_mark());
    let me = identity_of(fs.as_ref(), std::process::id())
        .ok_or("this process cannot be told apart from another")?;
    write_record(fs.as_ref(), &places.supervisor_record(), &me)
        .map_err(|e| format!("its record: {e}"))?;
    seams.moments.reached(RECORDED);
    let asked = Arc::new(Asked {
        stopper: Stopper::new(),
        fs: Arc::clone(&fs),
        mark: places.stop_mark(),
    });
    stop_on_signals(Arc::clone(&asked)).map_err(|e| format!("the signals: {e}"))?;
    Supervisor::new(Arc::clone(&seams.clock), settings)
        .run(
            programs(&fs, places, nats_server, &seams.moments),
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
    /// A supervisor was asked and has ended, with what it kept.
    Ended,
    /// Nothing kept this home.
    NothingRunning,
}

/// How long a stop waits for the supervisor to end what it keeps: past the time it gives each program.
const STOP_WAITS: Duration = Duration::from_secs(60);

/// Stops the supervisor of the home at `data`, and with it the daemon and the bus: the mark first, the signal after, and a
/// wait until its lock is free.
pub fn stop(fs: &dyn Fs, places: &Places) -> Result<Stopped, String> {
    let Some(who) = read_record(fs, &places.supervisor_record()).filter(|who| lives(fs, who))
    else {
        return Ok(Stopped::NothingRunning);
    };
    fs.write_atomic(
        &places.stop_mark(),
        b"stop\n",
        Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .map_err(|e| format!("the mark of the stop: {e}"))?;
    signal_process(fs, &who, libc::SIGTERM).map_err(|e| format!("the signal: {e}"))?;
    // The supervisor holds its lock until it is gone: taking it is the proof it is.
    lock_within(fs, &places.supervisor_lock(), STOP_WAITS)
        .map(|_| Stopped::Ended)
        .map_err(|e| format!("the supervisor did not end: {e}"))
}
