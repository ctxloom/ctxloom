//! The broker's files, beside the supervisor's pids in the daemon directory:
//! the pid of the nats-server the supervisor runs, the record a client reads
//! to reach it (its url, its per-start token), the config and token the
//! server reads, its store, its ports and its log, and the record of a
//! give-up. Every secret is 0600 in the 0700 directory. The store is a cache
//! the supervisor wipes at every broker start, never the history.

use std::path::PathBuf;

use file_system::Perms;
use os::Mode;
use serde::{Deserialize, Serialize};

use super::files::{DaemonFiles, FILE_MODE};

/// The pid of the broker the supervisor runs, recorded while it does.
pub const BROKER_PID_FILE: &str = "broker.pid";

/// The record a client reads to reach the broker ([`BrokerRecord`]),
/// written once it answers and removed when it is gone.
pub const BROKER_RECORD_FILE: &str = "broker";

/// The server's config, written at each start: it holds the token.
pub const BROKER_CONF_FILE: &str = "broker.conf";

/// The broker's own log.
pub const BROKER_LOG_FILE: &str = "broker.log";

/// Why the supervisor stopped restarting the broker ([`BrokerGaveUp`]).
pub const BROKER_GAVE_UP_FILE: &str = "broker.gaveup";

/// The broker's JetStream store: a cache, wiped at every broker start.
pub const BROKER_STORE_DIR: &str = "broker-store";

/// Where the server writes its ports file.
pub const BROKER_PORTS_DIR: &str = "broker-ports";

/// This build's reading of the broker record and the give-up.
pub const BROKER_FORMAT: u32 = 1;

/// How a client reaches the broker: the address and token of this
/// supervisor's broker, which a restart keeps. Its pid is `broker.pid`'s.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrokerRecord {
    pub format: u32,
    pub url: String,
    pub token: String,
    pub version: String,
}

/// Why the supervisor stopped restarting the broker: the diagnostic's code
/// and its message, as the supervisor's log says it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrokerGaveUp {
    pub format: u32,
    pub code: String,
    pub why: String,
}

impl DaemonFiles {
    fn broker_path(&self, name: &str) -> PathBuf {
        self.instance_dir().join(name)
    }

    /// The server's config file.
    pub fn broker_conf_path(&self) -> PathBuf {
        self.broker_path(BROKER_CONF_FILE)
    }

    /// The broker's store directory.
    pub fn broker_store_dir(&self) -> PathBuf {
        self.broker_path(BROKER_STORE_DIR)
    }

    /// The directory the server writes its ports file in.
    pub fn broker_ports_dir(&self) -> PathBuf {
        self.broker_path(BROKER_PORTS_DIR)
    }

    /// The broker's log.
    pub fn broker_log_path(&self) -> PathBuf {
        self.broker_path(BROKER_LOG_FILE)
    }

    /// The pid of the broker, as the supervisor recorded it.
    pub fn broker_pid(&self) -> Option<u32> {
        let bytes = self.fs.read(&self.broker_path(BROKER_PID_FILE)).ok()?;
        String::from_utf8(bytes).ok()?.trim().parse().ok()
    }

    /// Record the pid of the broker the supervisor runs.
    pub fn record_broker_pid(&self, pid: u32) -> std::io::Result<()> {
        self.private(BROKER_PID_FILE, pid.to_string().as_bytes())
    }

    /// Where the broker with this pid listens, as its ports file says
    /// (`{"nats":["nats://127.0.0.1:41245"]}`), once it does.
    pub fn broker_url(&self, pid: u32) -> Option<String> {
        let ports = self
            .broker_ports_dir()
            .join(format!("nats-server_{pid}.ports"));
        let found: serde_json::Value = serde_json::from_slice(&self.fs.read(&ports).ok()?).ok()?;
        found.get("nats")?.get(0)?.as_str().map(str::to_string)
    }

    /// Whether `path` is a file.
    pub fn is_file(&self, path: &std::path::Path) -> bool {
        self.fs
            .metadata(path)
            .is_ok_and(|meta| meta.kind == file_system::Kind::File)
    }

    /// Write the server's config, 0600: it holds the token, which never
    /// goes on the command line.
    pub fn write_broker_conf(&self, text: &str) -> std::io::Result<()> {
        self.private(BROKER_CONF_FILE, text.as_bytes())
    }

    /// Advertise the broker: the record, 0600, written whole or not at all.
    pub fn publish_broker(&self, record: &BrokerRecord) -> std::io::Result<()> {
        let bytes = serde_json::to_vec(record).map_err(std::io::Error::other)?;
        self.private(BROKER_RECORD_FILE, &bytes)
    }

    /// The broker's record, if there is one this build reads: a format
    /// newer than this build's, or a file that is no record, is none.
    pub fn broker_record(&self) -> Option<BrokerRecord> {
        let bytes = self.fs.read(&self.broker_path(BROKER_RECORD_FILE)).ok()?;
        let record: BrokerRecord = serde_json::from_slice(&bytes).ok()?;
        (record.format <= BROKER_FORMAT).then_some(record)
    }

    /// Record that the supervisor gave up on the broker.
    pub fn record_broker_gave_up(&self, code: &str, why: &str) -> std::io::Result<()> {
        let record = BrokerGaveUp {
            format: BROKER_FORMAT,
            code: code.to_string(),
            why: why.to_string(),
        };
        let bytes = serde_json::to_vec(&record).map_err(std::io::Error::other)?;
        self.private(BROKER_GAVE_UP_FILE, &bytes)
    }

    /// What the give-up record says, if there is one this build reads.
    pub fn broker_gave_up(&self) -> Option<BrokerGaveUp> {
        let bytes = self.fs.read(&self.broker_path(BROKER_GAVE_UP_FILE)).ok()?;
        let record: BrokerGaveUp = serde_json::from_slice(&bytes).ok()?;
        (record.format <= BROKER_FORMAT).then_some(record)
    }

    /// There is no broker: its record, pid, config and give-up are removed.
    pub fn withdraw_broker(&self) {
        for name in [
            BROKER_RECORD_FILE,
            BROKER_PID_FILE,
            BROKER_CONF_FILE,
            BROKER_GAVE_UP_FILE,
        ] {
            let _ = self.fs.remove_file(&self.broker_path(name));
        }
    }

    /// The broker process is gone: its pid is removed, its record stays.
    pub fn broker_down(&self) {
        let _ = self.fs.remove_file(&self.broker_path(BROKER_PID_FILE));
    }

    /// Empty the broker's store: a cache of events whose history is the
    /// event store's, wiped when a supervisor starts its first broker, never
    /// at a restart.
    pub fn wipe_broker_store(&self) -> std::io::Result<()> {
        self.remove_dir(&self.broker_store_dir())
    }

    /// Empty the directory the server writes its ports file in.
    pub fn clear_broker_ports(&self) -> std::io::Result<()> {
        self.remove_dir(&self.broker_ports_dir())
    }

    fn remove_dir(&self, dir: &std::path::Path) -> std::io::Result<()> {
        match self.fs.remove_dir_all(dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// The broker's store and ports directories, made, 0700.
    pub fn make_broker_dirs(&self) -> std::io::Result<()> {
        self.private_dir(self.instance_dir())?;
        self.private_dir(&self.broker_store_dir())?;
        self.private_dir(&self.broker_ports_dir())
    }

    fn private(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        self.private_dir(self.instance_dir())?;
        self.fs.write_atomic(
            &self.broker_path(name),
            bytes,
            Perms::Exact(Mode::from_bits(FILE_MODE)),
        )
    }
}

#[cfg(test)]
#[path = "broker_files.test.rs"]
mod tests;
