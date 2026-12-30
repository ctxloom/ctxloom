//! The record of connections: a file for each run, a line of JSON for each connection, in the names of OpenTelemetry's semantic
//! conventions (v1.46.0, where they are stable) and `ctxloom.` for what it has no name for. Kept for the person to read; no box sees it.

use std::path::PathBuf;
use std::sync::Arc;

use container_ports::{Connection, ConnectionRecords, RuntimeError};
use file_system::{Fs, Perms};
use os::Mode;
use serde_json::{json, Map, Value};

pub struct FileRecords {
    fs: Arc<dyn Fs>,
    /// Where the files lie.
    root: PathBuf,
}

impl FileRecords {
    pub fn new(fs: Arc<dyn Fs>, root: PathBuf) -> FileRecords {
        FileRecords { fs, root }
    }
}

/// One connection as a line of the record.
pub fn line(run: &str, c: &Connection) -> Value {
    let mut line = Map::new();
    let mut put = |key: &str, value: Value| {
        line.insert(key.to_owned(), value);
    };
    put("id", json!(c.id));
    put("ctxloom.run", json!(run));
    put("server.address", json!(c.server_address));
    if let Some(port) = c.server_port {
        put("server.port", json!(port));
    }
    if let Some(peer) = &c.peer_address {
        put("network.peer.address", json!(peer));
    }
    put("network.transport", json!(c.transport));
    if let Some(protocol) = &c.protocol {
        put("network.protocol.name", json!(protocol));
    }
    put("start_time", json!(c.start));
    if let Some(end) = &c.end {
        put("end_time", json!(end));
    }
    put("ctxloom.outcome", json!(c.outcome.word()));
    if let Some(why) = &c.error_type {
        put("error.type", json!(why));
    }
    if let Some(bytes) = c.bytes_in {
        put("ctxloom.bytes_in", json!(bytes));
    }
    if let Some(bytes) = c.bytes_out {
        put("ctxloom.bytes_out", json!(bytes));
    }
    Value::Object(line)
}

fn fail(path: &std::path::Path, e: &std::io::Error) -> RuntimeError {
    RuntimeError::Files {
        path: path.display().to_string(),
        ext_err_txt: e.to_string(),
    }
}

impl ConnectionRecords for FileRecords {
    fn keep(&self, run: &str, connections: &[Connection]) -> Result<(), RuntimeError> {
        let valid = !run.is_empty() && run.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        let path = self.root.join(format!("{run}.jsonl"));
        if !valid {
            return Err(fail(
                &path,
                &std::io::Error::other("a run id that is no file name"),
            ));
        }
        self.fs
            .create_dir_all(&self.root, Mode::DIR)
            .map_err(|e| fail(&self.root, &e))?;
        let held = self.fs.read_to_string(&path).unwrap_or_default();
        let mut lines: Vec<Value> = held
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        for connection in connections {
            let new = line(run, connection);
            match lines.iter_mut().find(|l| l.get("id") == new.get("id")) {
                Some(old) => *old = new,
                None => lines.push(new),
            }
        }
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        // Not for the box, nor for anyone but the person: no other user reads it.
        self.fs
            .write_atomic(&path, text.as_bytes(), Perms::Exact(Mode::from_bits(0o600)))
            .map_err(|e| fail(&path, &e))
    }
}

#[cfg(test)]
#[path = "records.test.rs"]
mod tests;
