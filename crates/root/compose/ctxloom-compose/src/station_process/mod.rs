//! The station process's shell (S9): the adapters under `site-station`'s ports and the hidden
//! verb `ctxloom station-process` that runs them, as `ctxloom runner` is the runner's.
//! Everything the station does to the daemon goes through [`site_station::Link`], which the gate's
//! holder admission (S7) fills over the shared pinned TLS, credentialed as every other client is
//! (R-station-tls); until then the verb takes the site's lock, is refused its attach by
//! [`site_station::UnadmittedLink`], and exits 1. It binds no transport of its own. A station is
//! started only by ctxloom's own launch or by the daemon's `LaunchStation` effect.
//!
//! - [`shell`]: the process clock, the stop flag, and the use the station reads.
//! - [`hosts`]: the daemon's `StationHosts`, spawning the verb detached.
//! - [`site_lock`]: the site's one-station lock, an OS `flock` on `station/lock` that the
//!   station holds for its life and the kernel frees at its death.
//! - the verb: serve. The human's `ctxloom station status` is the visible verb;
//!   [`site_lock_held`] is the probe of whether a station holds the site's lock.
//!
//! The files (lock, bootstrap, log) are per HOME, not per site: a home is one site's (the host's,
//! or a container's own filesystem), and a container's station keeps its files in the container
//! (runner-io design 7.6), so two sites never share a `station/` directory.
//!
//! The verb stops on SIGTERM or SIGINT: its loop reads a flag the signals raise
//! ([`shell::StopOnSignal`]), so a clean stop sends the release. Where the process cannot listen
//! for them it says so and runs on without ([`shell::StopOnSignal::never`]); it is then ended by
//! being killed, which frees the site's lock.

mod hosts;
mod shell;
mod site_lock;

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use file_system::{Fs, Os};
use process_env::EnvSnapshot;
use site_station::{Config, Exit, Station, UnadmittedLink};

pub use hosts::ProcessStationHosts;
pub use shell::{NeverUsed, ProcessClock, StopOnSignal, STATION_DIR};
pub use site_lock::{lock_path, site_lock_held, FileSiteLock};

/// The hidden verb a station process is started as.
pub const STATION_VERB: &str = "station-process";

/// How long a station with nothing using it stays (about 15 minutes).
pub const IDLE_AFTER: Duration = Duration::from_secs(15 * 60);

/// The signals that stop the station: a clean stop, which releases.
const HEARD: [os::Signal; 2] = [os::Signal::Terminate, os::Signal::Interrupt];

/// How often the station looks at its clock and its ports.
const ROUND: Duration = Duration::from_secs(1);

/// The station verb's arguments.
#[derive(clap::Parser, Debug)]
#[command(name = "ctxloom station-process", about = None, long_about = None)]
struct StationCli {
    /// The site's home: its `station/` directory holds the site's lock.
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

/// Run the station of this process until it ends. It takes the site's lock first.
fn serve(fs: &Arc<dyn Fs>, home: &Path, say: impl Fn(String)) -> u8 {
    let mut station = Station::new(
        FileSiteLock::new(Arc::clone(fs), home),
        UnadmittedLink,
        ProcessClock::new(),
        NeverUsed,
        Config {
            idle_after: IDLE_AFTER,
        },
    );
    let stop = StopOnSignal::listening(|| fs.os().signals(&HEARD), &HEARD).unwrap_or_else(|why| {
        say(format!(
            "cannot listen for SIGTERM and SIGINT ({why}): a signal ends the station"
        ));
        StopOnSignal::never()
    });
    match drive(&mut station, &stop, ROUND) {
        Exit::Idle | Exit::Stopped => 0,
        Exit::Failed(why) => {
            say(why.to_string());
            1
        }
    }
}

/// Tick `station` every `round` until it exits.
fn drive<K, L, C, U>(
    station: &mut Station<K, L, C, U>,
    stop: &StopOnSignal,
    round: Duration,
) -> Exit
where
    K: site_station::SiteLock,
    L: site_station::Link,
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

#[cfg(test)]
#[path = "station.test.rs"]
mod tests;

#[cfg(test)]
#[path = "site_lock.test.rs"]
mod site_lock_tests;
