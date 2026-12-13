//! The daemon's `StationHosts`: the station verb spawned detached, its
//! bootstrap in a file only its user reads (as a runner's is).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use daemon_application::StationHosts;
use file_system::{Fs, Open, Perms};
use os::Mode;
use run_ports::Token;

use super::STATION_VERB;

/// The bootstrap's file, under the site's `station/` directory.
const BOOTSTRAP_FILE: &str = "bootstrap";

/// The station's log: its stderr, appended to.
const LOG_FILE: &str = "station.log";

/// [`StationHosts`] spawning `ctxloom station-process` processes.
pub struct ProcessStationHosts {
    pub fs: Arc<dyn Fs>,
    /// The ctxloom binary the station verb is run from.
    pub program: PathBuf,
    /// The site's home: what a station is told, and where it keeps its files.
    pub home: PathBuf,
    /// The environment each station process is started with: the daemon's
    /// kept variables alone.
    pub env: Vec<(OsString, OsString)>,
}

impl ProcessStationHosts {
    /// The arguments of the station of `site`, its bootstrap file at `bootstrap`.
    pub fn args(&self, site: &str, bootstrap: &Path) -> Vec<OsString> {
        vec![
            STATION_VERB.into(),
            "--home".into(),
            self.home.as_os_str().to_os_string(),
            "--site".into(),
            site.into(),
            "--bootstrap".into(),
            bootstrap.as_os_str().to_os_string(),
        ]
    }
}

impl StationHosts for ProcessStationHosts {
    fn start(&self, site: &str, bootstrap: &Token) -> Result<u32, String> {
        let dir = self.home.join(super::STATION_DIR);
        self.fs
            .create_dir_all(&dir, Mode::from_bits(0o700))
            .map_err(|e| e.to_string())?;
        let file = dir.join(BOOTSTRAP_FILE);
        self.fs
            .write_atomic(
                &file,
                bootstrap.to_text().as_bytes(),
                Perms::Exact(Mode::from_bits(0o600)),
            )
            .map_err(|e| e.to_string())?;
        let mut command = os::process::Detach::new(&self.program);
        command
            .args(self.args(site, &file))
            .env_clear()
            .envs(self.env.clone())
            .current_dir(&dir);
        if let Ok(log) = self
            .fs
            .open(&dir.join(LOG_FILE), Open::Append(Mode::from_bits(0o600)))
        {
            command.stderr(os::process::Stream::File(log));
        }
        os::process::spawn_detached(command)
            .map(|detached| detached.id())
            .map_err(|e| e.to_string())
    }
}
