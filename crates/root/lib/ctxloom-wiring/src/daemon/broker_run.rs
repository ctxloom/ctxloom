//! The broker over the real thing: the pinned nats-server beside the ctxloom
//! executable, run as the supervisor's child. The decisions are
//! [`super::broker`]'s; this hands it its means.
//!
//! Each start kills the broker an earlier supervisor left (its recorded pid:
//! stuck-boil, no identity check, as for the server), wipes the store (a
//! cache of events whose history is the event store's, so no upgrade or
//! half-written store can wedge a start), checks the sibling is the pinned
//! version, writes a config with a fresh token (0600, never on the command
//! line) and spawns it on a port it picks (`-1`, read from its ports file).
//! It is ready when JetStream answers an account-info request, not when the
//! process exists.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use coded_diagnostic::Diagnostic;
use ctxloom_compose::daemon::broker_files::{BrokerRecord, BROKER_FORMAT};
use ctxloom_compose::daemon::files::DaemonFiles;

use super::broker::{Endpoint, Process, Unstarted};
use super::broker_error::BrokerError;
use super::pid;
use super::supervise_run::said;

/// The pin: the version this build runs, and the archives' checksums.
const PIN: &str = include_str!("../../nats-server.pin");

/// The sibling's file name, with the platform's executable suffix.
pub(crate) fn sibling_name() -> String {
    format!("nats-server{}", std::env::consts::EXE_SUFFIX)
}

/// How long the broker is given to answer one JetStream request.
const LOOK_BOUND: Duration = Duration::from_secs(2);

/// How long a broker left by an earlier supervisor is given to die once it
/// is killed.
const ORPHAN_BOUND: Duration = Duration::from_secs(5);

/// The server's store caps: a backstop, as the stream's own limits are the
/// application's.
const MAX_FILE_STORE: &str = "1GB";
const MAX_MEMORY_STORE: &str = "64MB";
const LOG_SIZE_LIMIT: &str = "10MB";

/// The version the pin names, `v2.14.10`.
pub(crate) fn pinned_version() -> &'static str {
    PIN.lines()
        .find_map(|line| line.strip_prefix("version="))
        .unwrap_or_default()
}

/// Where the sibling is: beside `executable`, never searched for on PATH.
pub(crate) fn sibling_of(executable: &Path) -> PathBuf {
    executable.with_file_name(sibling_name())
}

/// The broker as `files` and the sibling at `sibling` make it.
pub(crate) struct Real<'f> {
    pub files: &'f DaemonFiles,
    pub sibling: PathBuf,
    /// What this supervisor's brokers share, once the first is started: a
    /// restarted broker comes back on the same address with the same token,
    /// since a client's reconnect retries the ones it first had. The
    /// supervisor's own private state.
    pub fixed: std::cell::RefCell<Option<Fixed>>,
}

/// The token of this supervisor's brokers and, once the first answers, the
/// port the server picked for it.
pub(crate) struct Fixed {
    token: String,
    port: Option<u16>,
}

impl<'f> Real<'f> {
    pub(crate) fn new(files: &'f DaemonFiles, sibling: PathBuf) -> Real<'f> {
        Real {
            files,
            sibling,
            fixed: std::cell::RefCell::new(None),
        }
    }
}

/// What `<sibling> --version` says, as the version: `v2.14.10`.
fn version_of(sibling: &Path) -> Result<String, String> {
    let out = Command::new(sibling)
        .arg("--version")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    let said = String::from_utf8_lossy(&out.stdout);
    said.trim()
        .rsplit(' ')
        .next()
        .filter(|version| !version.is_empty())
        .map(str::to_string)
        .ok_or_else(|| "it said no version".to_string())
}

/// A fresh token: 256 bits of the OS entropy, in hex.
fn minted() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(hex::encode(bytes))
}

/// `text` as a config string.
fn quoted(path: &Path) -> String {
    let text = path
        .display()
        .to_string()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    format!("\"{text}\"")
}

/// The server's config: loopback only, a port it picks, the token, a
/// bounded store, and a log of its own.
pub(crate) fn config_text(files: &DaemonFiles, token: &str, port: Option<u16>) -> String {
    format!(
        "host: 127.0.0.1\n\
         port: {port}\n\
         authorization {{\n  token: \"{token}\"\n}}\n\
         jetstream {{\n  store_dir: {store}\n  max_file_store: {MAX_FILE_STORE}\n  max_memory_store: {MAX_MEMORY_STORE}\n}}\n\
         log_file: {log}\n\
         logfile_size_limit: {LOG_SIZE_LIMIT}\n",
        port = port.map_or("-1".to_string(), |port| port.to_string()),
        store = quoted(&files.broker_store_dir()),
        log = quoted(&files.broker_log_path()),
    )
}

impl Real<'_> {
    /// Kill the broker an earlier supervisor left, if one is recorded.
    fn reap_orphan(&self) {
        let Some(orphan) = self.files.broker_pid() else {
            return;
        };
        if pid::exited(orphan) {
            return;
        }
        said(&format!(
            "broker: killing the one an earlier supervisor left (pid {orphan})"
        ));
        let _ = pid::signal("-KILL", orphan);
        let started = Instant::now();
        while !pid::exited(orphan) && started.elapsed() < ORPHAN_BOUND {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn missing(&self) -> Unstarted {
        Unstarted::Permanent(BrokerError::Missing {
            path: self.sibling.display().to_string(),
        })
    }

    /// Start a broker. The first of a supervisor kills the one an earlier
    /// supervisor left, clears the records and wipes the store (a cache of
    /// events whose history is the event store's) and mints the token; a
    /// restart keeps the store, the token and the port. The sibling is
    /// checked against the pin every time.
    pub(crate) fn start(&self) -> Result<Box<dyn Process>, Unstarted> {
        self.reap_orphan();
        let fail = |what: &str, e: &dyn std::fmt::Display| Unstarted::Retry(format!("{what}: {e}"));
        let first = self.fixed.borrow().is_none();
        if first {
            self.files.withdraw_broker();
            self.files
                .wipe_broker_store()
                .map_err(|e| fail("the broker's store", &e))?;
        }
        self.files
            .clear_broker_ports()
            .and_then(|()| self.files.make_broker_dirs())
            .map_err(|e| fail("the broker's directories", &e))?;
        if !self.files.is_file(&self.sibling) {
            return Err(self.missing());
        }
        let expected = pinned_version();
        let found = version_of(&self.sibling).map_err(|e| fail("its version", &e))?;
        if found != expected {
            return Err(Unstarted::Permanent(BrokerError::Version {
                path: self.sibling.display().to_string(),
                found,
                expected: expected.to_string(),
            }));
        }
        if first {
            let token = minted().map_err(|e| fail("a token", &e))?;
            *self.fixed.borrow_mut() = Some(Fixed { token, port: None });
        }
        let (token, port) = {
            let fixed = self.fixed.borrow();
            let fixed = fixed.as_ref().expect("fixed at the first start");
            (fixed.token.clone(), fixed.port)
        };
        self.files
            .write_broker_conf(&config_text(self.files, &token, port))
            .map_err(|e| fail("its config", &e))?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| fail("a runtime", &e))?;
        let child = Command::new(&self.sibling)
            .arg("-c")
            .arg(self.files.broker_conf_path())
            .arg("--ports_file_dir")
            .arg(self.files.broker_ports_dir())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| fail("its start", &e))?;
        self.files
            .record_broker_pid(child.id())
            .map_err(|e| fail("its pid", &e))?;
        Ok(Box::new(NatsChild {
            files: self.files.clone(),
            child,
            url: port.map(|port| format!("nats://127.0.0.1:{port}")),
            token,
            runtime,
        }))
    }

    /// The broker answers: tell clients where it is.
    pub(crate) fn publish(&self, process: &dyn Process) {
        let Some(Endpoint { url, token }) = process.endpoint() else {
            said("broker: ready, but its address is not known: no record");
            return;
        };
        if let Some(fixed) = self.fixed.borrow_mut().as_mut() {
            fixed.port = url.rsplit(':').next().and_then(|port| port.parse().ok());
        }
        let record = BrokerRecord {
            format: BROKER_FORMAT,
            url,
            token,
            version: pinned_version().to_string(),
        };
        if let Err(e) = self.files.publish_broker(&record) {
            said(&format!("broker: its record could not be written: {e}"));
        }
    }

    /// The watch gave up: remember why, for status and doctor.
    pub(crate) fn gave_up(&self, why: &BrokerError) {
        if let Err(e) = self
            .files
            .record_broker_gave_up(why.code(), &why.to_string())
        {
            said(&format!("broker: the give-up could not be recorded: {e}"));
        }
    }
}

/// Bind `$means` to the means of the real broker `$real`, on the machine's
/// clock, `$asked` saying whether the supervisor was asked to stop. A macro,
/// not a function: the means borrow locals that must live as long as the
/// server's supervision, which no callback's lifetime can say.
macro_rules! broker_means {
    ($real:expr, $asked:expr => $means:ident) => {
        let real: &$crate::daemon::broker_run::Real<'_> = &$real;
        let started = ::std::time::Instant::now();
        let spawn = || real.start();
        let wait = |span: ::std::time::Duration| ::std::thread::sleep(span);
        let now = || started.elapsed();
        let terminate = |pid: u32| $crate::daemon::pid::signal("-TERM", pid);
        let kill = |pid: u32| $crate::daemon::pid::signal("-KILL", pid);
        let publish = |process: &dyn $crate::daemon::broker::Process| real.publish(process);
        let down = || real.files.broker_down();
        let withdraw = || real.files.withdraw_broker();
        let gave_up = |why: &$crate::daemon::broker_error::BrokerError| real.gave_up(why);
        let $means = $crate::daemon::broker::BrokerMeans {
            spawn: &spawn,
            wait: &wait,
            now: &now,
            asked_to_stop: $asked,
            terminate: &terminate,
            kill: &kill,
            publish: &publish,
            down: &down,
            withdraw: &withdraw,
            gave_up: &gave_up,
            say: &$crate::daemon::supervise_run::said,
        };
    };
}
pub(crate) use broker_means;

/// The nats-server child.
struct NatsChild {
    child: Child,
    files: DaemonFiles,
    token: String,
    /// Where it listens, once its ports file says.
    url: Option<String>,
    runtime: tokio::runtime::Runtime,
}

/// Whether JetStream answers an account-info request at `url` for `token`.
async fn jetstream_answers(url: &str, token: &str) -> bool {
    let connected = async_nats::ConnectOptions::with_token(token.to_string())
        .connection_timeout(LOOK_BOUND)
        .connect(url);
    let Ok(Ok(client)) = tokio::time::timeout(LOOK_BOUND, connected).await else {
        return false;
    };
    let jetstream = async_nats::jetstream::new(client);
    tokio::time::timeout(LOOK_BOUND, jetstream.query_account())
        .await
        .is_ok_and(|account| account.is_ok())
}

impl Process for NatsChild {
    fn endpoint(&self) -> Option<Endpoint> {
        Some(Endpoint {
            url: self.url.clone()?,
            token: self.token.clone(),
        })
    }

    fn id(&self) -> u32 {
        self.child.id()
    }

    fn exited(&mut self) -> bool {
        self.child.try_wait().ok().flatten().is_some()
    }

    fn ready(&mut self) -> bool {
        if self.url.is_none() {
            self.url = self.files.broker_url(self.child.id());
        }
        let Some(url) = &self.url else {
            return false;
        };
        self.runtime.block_on(jetstream_answers(url, &self.token))
    }
}

#[cfg(test)]
#[path = "broker_run.test.rs"]
mod tests;
