use std::ffi::OsString;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bearer_token::Token;
use broker_pin::Found;
use file_system::{Fs, Perms};
use os::Mode;

use crate::config::{Config, Pings};
use crate::error::BusError;
use crate::key::Keys;

/// The program to start for the bus, as the supervisor starts it. It holds no key: the key is in the config file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<OsString>,
    /// Where the bus can be reached once it runs.
    pub url: String,
}

/// What the `nats-server` must be: the version it says and, where one is pinned, the SHA-256 of its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expected {
    pub version: String,
    pub sha256: Option<String>,
}

impl Expected {
    /// The pin of this install (`broker-pin`): its version and the checksum pinned for this machine.
    pub fn pinned() -> Expected {
        Expected {
            version: broker_pin::pinned_version().to_string(),
            sha256: broker_pin::pinned_binary_sha256().map(str::to_string),
        }
    }
}

/// The bus of this machine: where its files are and how to make it ready to start.
pub struct Bus {
    fs: Arc<dyn Fs>,
    nats_server: PathBuf,
    dir: PathBuf,
    pub(crate) keys: Arc<dyn Keys>,
    pings: Pings,
    expected: Expected,
}

fn files(what: &str, e: impl ToString) -> BusError {
    BusError::Files {
        what: what.to_string(),
        ext_err_txt: e.to_string(),
    }
}

/// The address the bus in `dir` was last started on, for a client that has no bus of its own to ask. It holds no key.
pub fn endpoint_in(fs: &dyn Fs, dir: &Path) -> Option<String> {
    let text = fs.read_to_string(&dir.join("endpoint")).ok()?;
    let url = text.trim();
    url.starts_with("nats://").then(|| url.to_string())
}

impl Bus {
    /// The bus whose files are in `dir` (an absolute path), run from the `nats_server` program that must be `expected`, with
    /// the key of `keys`.
    pub fn new(
        fs: Arc<dyn Fs>,
        nats_server: &Path,
        dir: &Path,
        keys: Arc<dyn Keys>,
        pings: Pings,
        expected: Expected,
    ) -> Bus {
        Bus {
            fs,
            nats_server: nats_server.to_path_buf(),
            dir: dir.to_path_buf(),
            keys,
            pings,
            expected,
        }
    }

    fn conf(&self) -> PathBuf {
        self.dir.join("nats.conf")
    }

    fn record(&self) -> PathBuf {
        self.dir.join("endpoint")
    }

    /// The address of the bus, as the last start recorded it. It holds no key.
    pub fn endpoint(&self) -> Option<String> {
        endpoint_in(self.fs.as_ref(), &self.dir)
    }

    /// The program is there, runs, says the wanted version and is the wanted file (`broker-pin` judges it).
    fn check_program(&self) -> Result<(), BusError> {
        let path = self.nats_server.display().to_string();
        let found = broker_pin::inspect(
            self.fs.as_ref(),
            &self.nats_server,
            &self.expected.version,
            self.expected.sha256.as_deref(),
        );
        match found {
            Found::Sound => Ok(()),
            Found::Missing => Err(BusError::BinaryMissing { path }),
            Found::Unreadable(why) => Err(BusError::BinaryUnusable {
                path,
                ext_err_txt: why,
            }),
            Found::Version { found } => Err(BusError::BinaryVersion {
                path,
                found,
                expected: self.expected.version.clone(),
            }),
            Found::Altered { found, expected } => Err(BusError::BinaryAltered {
                path,
                found,
                expected,
            }),
        }
    }

    /// The port: the one the last start had, when it is free, else one the system gives.
    fn port(&self) -> Result<u16, BusError> {
        let before = self
            .endpoint()
            .and_then(|url| url.rsplit(':').next().and_then(|p| p.parse::<u16>().ok()));
        let free = |port: u16| TcpListener::bind(("127.0.0.1", port)).map(|l| l.local_addr());
        if let Some(port) = before {
            if free(port).is_ok() {
                return Ok(port);
            }
        }
        free(0)
            .map_err(|e| files("a port", e))?
            .map(|addr| addr.port())
            .map_err(|e| files("a port", e))
    }

    /// Everything a start needs, made ready: the program checked, the key made if there is none, a port, the config
    /// written (0600) and the address recorded. Called before every start, so a restarted bus has what it needs.
    pub fn prepare(&self) -> Result<Launch, BusError> {
        self.check_program()?;
        let key: Token = self.keys.shared()?;
        let port = self.port()?;
        self.fs
            .create_dir_all(&self.dir, Mode::from_bits(0o700))
            .map_err(|e| files("its directory", e))?;
        let store = self.dir.join("jetstream");
        let log = self.dir.join("nats.log");
        let config = Config {
            port,
            store_dir: &store,
            log_file: &log,
            pings: self.pings,
        };
        self.fs
            .write_atomic(
                &self.conf(),
                config.text(&key).as_bytes(),
                Perms::Exact(Mode::PRIVATE_FILE),
            )
            .map_err(|e| files("its config", e))?;
        let url = format!("nats://127.0.0.1:{port}");
        self.fs
            .write_atomic(
                &self.record(),
                url.as_bytes(),
                Perms::Exact(Mode::PRIVATE_FILE),
            )
            .map_err(|e| files("its address", e))?;
        Ok(Launch {
            program: self.nats_server.clone(),
            args: vec![OsString::from("-c"), self.conf().into_os_string()],
            url,
        })
    }
}

#[cfg(test)]
#[path = "bus.test.rs"]
mod tests;
