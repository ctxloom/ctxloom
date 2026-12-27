use std::ffi::OsString;
use std::io::Read;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use bearer_token::Token;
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

/// The bus of this machine: where its files are and how to make it ready to start.
pub struct Bus {
    fs: Arc<dyn Fs>,
    nats_server: PathBuf,
    dir: PathBuf,
    pub(crate) keys: Arc<dyn Keys>,
    pings: Pings,
    version_within: Duration,
}

/// How long the program is given to say its version: a nats-server answers at once, so this is only a bound.
const VERSION_WITHIN: Duration = Duration::from_secs(10);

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
    /// The bus whose files are in `dir` (an absolute path), run from the `nats_server` program, with the key of `keys`.
    pub fn new(
        fs: Arc<dyn Fs>,
        nats_server: &Path,
        dir: &Path,
        keys: Arc<dyn Keys>,
        pings: Pings,
    ) -> Bus {
        Bus {
            fs,
            nats_server: nats_server.to_path_buf(),
            dir: dir.to_path_buf(),
            keys,
            pings,
            version_within: VERSION_WITHIN,
        }
    }

    /// The same bus, giving the program `within` to say its version.
    pub fn asking_version_within(mut self, within: Duration) -> Bus {
        self.version_within = within;
        self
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

    /// The program is there, can be run, and says it is a nats-server.
    fn check_program(&self) -> Result<(), BusError> {
        let path = self.nats_server.display().to_string();
        let unusable = |why: &str| BusError::BinaryUnusable {
            path: path.clone(),
            ext_err_txt: why.to_string(),
        };
        let meta = match self.fs.metadata(&self.nats_server) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(BusError::BinaryMissing { path })
            }
            Err(e) => return Err(unusable(&e.to_string())),
        };
        if meta.kind != file_system::Kind::File || !meta.executable {
            return Err(unusable("it is not an executable file"));
        }
        let (success, said) = self
            .asked_its_version()
            .map_err(|e| unusable(&e.to_string()))?;
        if !success || !said.trim_start().starts_with("nats-server:") {
            return Err(unusable(
                "it does not say it is a nats-server when asked its version",
            ));
        }
        Ok(())
    }

    /// What the program says to `--version`, and whether it ended well; given `version_within`, after which it is killed.
    fn asked_its_version(&self) -> std::io::Result<(bool, String)> {
        let mut child = Command::new(&self.nats_server)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| std::io::Error::other("no output"))?;
        let (told, heard) = std::sync::mpsc::channel();
        // A program that says nothing and does not end never reaches the end of its output: the wait is on the channel.
        std::thread::spawn(move || {
            let mut said = Vec::new();
            let _ = std::io::Read::take(&mut stdout, 4096).read_to_end(&mut said);
            let _ = told.send(said);
        });
        match heard.recv_timeout(self.version_within) {
            Ok(said) => Ok((
                child.wait()?.success(),
                String::from_utf8_lossy(&said).into_owned(),
            )),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!(
                        "it did not answer --version within {} s",
                        self.version_within.as_secs_f32()
                    ),
                ))
            }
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
