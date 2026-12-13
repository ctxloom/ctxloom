//! The station process's shell (S9): the adapters under `site-station`'s ports
//! and the hidden verb `ctxloom station-process` that runs them, as `ctxloom runner`
//! is the runner's. Everything the station does to the daemon goes through
//! [`site_station::Link`], which the gate's holder admission (S7) fills; until
//! then the verb binds and publishes nothing, is refused its attach by
//! [`site_station::UnadmittedLink`], and exits 1. A station is started only by
//! ctxloom's own launch or by the daemon's `LaunchStation` effect.
//!
//! - [`shell`]: the loopback listener (127.0.0.1 only; every client is
//!   refused by [`site_station::RefusesEveryone`] until S7), the endpoint
//!   file, the process clock.
//! - [`hosts`]: the daemon's `StationHosts`, spawning the verb detached.
//! - the verb: serve. The human's `ctxloom station status` and `takeover` are the visible
//!   verbs; [`probe_endpoint`] is the one probe of a station's endpoint file.
//!
//! Stub, named: stop on a signal is not wired (the runner's signals are
//! async); the verb is stopped by the daemon's lapse or by being killed, and
//! its tick loop takes a stop flag nothing sets yet ([`shell::NeverStopped`]).

mod hosts;
mod shell;

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use file_system::{Fs, Os};
use process_env::EnvSnapshot;
use site_station::{Config, EndpointRecord, Exit, Station, UnadmittedLink};

pub use hosts::ProcessStationHosts;
pub use shell::{endpoint_path, FileEndpoint, Listener, NeverStopped, ProcessClock, STATION_DIR};

/// The hidden verb a station process is started as.
pub const STATION_VERB: &str = "station-process";

/// How long a station with nothing using it stays (about 15 minutes).
pub const IDLE_AFTER: Duration = Duration::from_secs(15 * 60);

/// How often the station looks at its clock and its ports.
const ROUND: Duration = Duration::from_secs(1);

/// The station verb's arguments.
#[derive(clap::Parser, Debug)]
#[command(name = "ctxloom station-process", about = None, long_about = None)]
struct StationCli {
    /// The site's home: its `station/` directory holds the endpoint file.
    #[arg(long)]
    home: PathBuf,
    /// The site's id.
    #[arg(long)]
    site: String,
    /// The file holding the bootstrap this station attaches with.
    #[arg(long)]
    bootstrap: Option<PathBuf>,
}

/// The station verb: `args` from the verb on. Exit code: 0 once it ended
/// cleanly (idle or stopped), 1 when it could not go on, 2 when its arguments
/// do not read.
pub fn main(args: Vec<OsString>, env: &EnvSnapshot) -> u8 {
    use clap::Parser as _;
    let say = |line: String| {
        let _ = writeln!(std::io::stderr(), "ctxloom station-process: {line}");
    };
    let cli = match StationCli::try_parse_from(args) {
        Ok(cli) => cli,
        Err(e) => {
            say(e.to_string());
            return 2;
        }
    };
    let host = os::host();
    let fs: Arc<dyn Fs> = match env.cwd().and_then(|cwd| Os::new(host.clone(), &cwd)) {
        Ok(fs) => Arc::new(fs),
        Err(why) => Arc::new(Os::without_cwd(host, why)),
    };
    serve(&fs, &cli.home, say)
}

/// Run the station of this process until it ends. It takes the loopback
/// address first, so the endpoint it publishes once attached is one it holds.
fn serve(fs: &Arc<dyn Fs>, home: &Path, say: impl Fn(String)) -> u8 {
    let listener = match Listener::bind(Arc::new(site_station::RefusesEveryone)) {
        Ok(listener) => listener,
        Err(why) => {
            say(format!("no loopback address: {why}"));
            return 1;
        }
    };
    let config = Config {
        idle_after: IDLE_AFTER,
        endpoint: EndpointRecord::loopback(listener.port()),
    };
    let mut station = Station::new(
        UnadmittedLink,
        FileEndpoint::new(Arc::clone(fs), home),
        ProcessClock::new(),
        listener.usage(),
        config,
    );
    match drive(&mut station, &NeverStopped, ROUND) {
        Exit::Idle | Exit::Stopped => 0,
        Exit::Failed(why) => {
            say(why.to_string());
            1
        }
    }
}

/// Tick `station` every `round` until it exits.
fn drive<L, E, C, U>(
    station: &mut Station<L, E, C, U>,
    stop: &NeverStopped,
    round: Duration,
) -> Exit
where
    L: site_station::Link,
    E: site_station::EndpointFile,
    C: site_station::Clock,
    U: site_station::Usage,
{
    loop {
        if let Some(exit) = station.tick(stop.requested()) {
            return exit;
        }
        std::thread::sleep(round);
    }
}

/// What the endpoint file of the station of the site at `home` says, and
/// whether anything answers at the address in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EndpointStatus {
    /// No station published an endpoint (or it retracted it on exit).
    Unpublished,
    /// The file is there and names no loopback address.
    Unreadable,
    /// The file names an address something answers at.
    Listening(EndpointRecord),
    /// The file names an address nothing answers at: a station that died
    /// without retracting it.
    Stale(EndpointRecord),
}

/// Read the endpoint file of the site at `home` and probe the address in it.
pub fn probe_endpoint(fs: &dyn Fs, home: &Path) -> EndpointStatus {
    let Ok(text) = fs.read_to_string(&endpoint_path(home)) else {
        return EndpointStatus::Unpublished;
    };
    let Some(record) = EndpointRecord::parse(&text) else {
        return EndpointStatus::Unreadable;
    };
    if shell::probe(&record) {
        EndpointStatus::Listening(record)
    } else {
        EndpointStatus::Stale(record)
    }
}

#[cfg(test)]
#[path = "station.test.rs"]
mod tests;

#[cfg(test)]
#[path = "takeover.test.rs"]
mod takeover_tests;
