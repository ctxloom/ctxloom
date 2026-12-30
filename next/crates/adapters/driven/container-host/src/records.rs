//! The record of connections: a file for each run, a line of JSON for each connection, in the names of OpenTelemetry's semantic
//! conventions (v1.46.0, where they are stable) and `ctxloom.` for what it has no name for. Kept for the person to read; no box sees it.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use container_ports::{Connection, ConnectionRecords, RuntimeError};
use file_system::{Fs, Perms};
use os::Mode;
use serde_json::{json, Map, Value};

/// How many connections a record keeps: more than a run of an agent makes in a day of work, and few enough to hold in memory and in a
/// file that a person can open. What comes past it is counted and said in the record itself.
const KEPT: usize = 20_000;
/// The key of the line that says how many connections were left out.
const OMITTED: &str = "ctxloom.omitted_connections";
/// The key, on the same line, of the ids of those that were left out: a connection that is left out again at the next read is the same
/// one, and is counted once.
const OMITTED_IDS: &str = "ctxloom.omitted_ids";
/// How long a name is kept, as the longest name of the internet is.
const LONGEST_NAME: usize = 253;

pub struct FileRecords {
    fs: Arc<dyn Fs>,
    /// Where the files lie.
    root: PathBuf,
    limit: usize,
}

impl FileRecords {
    pub fn new(fs: Arc<dyn Fs>, root: PathBuf) -> FileRecords {
        FileRecords::with_limit(fs, root, KEPT)
    }

    /// A record that keeps at most `limit` connections.
    pub fn with_limit(fs: Arc<dyn Fs>, root: PathBuf, limit: usize) -> FileRecords {
        FileRecords { fs, root, limit }
    }
}

/// A name as it is, or cut at what a name can be, with a mark that says it was.
fn cut(name: &str) -> String {
    if name.len() <= LONGEST_NAME {
        return name.to_owned();
    }
    format!("{}[cut]", &name[..name.floor_char_boundary(LONGEST_NAME)])
}
/// One connection as a line of the record.
pub fn line(run: &str, c: &Connection) -> Value {
    let mut line = Map::new();
    let mut put = |key: &str, value: Value| {
        line.insert(key.to_owned(), value);
    };
    put("id", json!(c.id));
    put("ctxloom.run", json!(run));
    put("server.address", json!(cut(&c.server_address)));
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
        // Only a record that is not there is an empty one. One that cannot be read, or holds what is no line of ours, is never written
        // over: what is there is the person's, and the new lines wait for it to be looked at.
        let held = match self.fs.read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(fail(&path, &e)),
        };
        let mut lines: Vec<Value> = Vec::new();
        let mut at: HashMap<String, usize> = HashMap::new();
        let mut omitted: u64 = 0;
        let mut omitted_ids: BTreeSet<String> = BTreeSet::new();
        for line in held.lines() {
            let value: Value = serde_json::from_str(line).map_err(|e| {
                fail(
                    &path,
                    &std::io::Error::other(format!("a line that is no JSON: {e}")),
                )
            })?;
            if let Some(n) = value.get(OMITTED).and_then(Value::as_u64) {
                let ids = value.get(OMITTED_IDS).and_then(Value::as_array);
                omitted_ids.extend(
                    ids.into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .map(str::to_owned),
                );
                // What an older record counted without naming it stays counted.
                omitted = n.saturating_sub(omitted_ids.len() as u64);
            } else if let Some(id) = value.get("id").and_then(Value::as_str) {
                at.insert(id.to_owned(), lines.len());
                lines.push(value);
            }
        }
        for connection in connections {
            let new = line(run, connection);
            match at.get(&connection.id) {
                Some(&index) => lines[index] = new,
                None if lines.len() < self.limit => {
                    at.insert(connection.id.clone(), lines.len());
                    lines.push(new);
                }
                None => {
                    omitted_ids.insert(connection.id.clone());
                }
            }
        }
        let mut text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        if omitted + omitted_ids.len() as u64 > 0 {
            text.push_str(&format!(
                "{}\n",
                json!({ OMITTED: omitted + omitted_ids.len() as u64, OMITTED_IDS: omitted_ids })
            ));
        }
        // Not for the box, nor for anyone but the person: no other user reads it.
        self.fs
            .write_atomic(&path, text.as_bytes(), Perms::Exact(Mode::from_bits(0o600)))
            .map_err(|e| fail(&path, &e))
    }
}

#[cfg(test)]
#[path = "records.test.rs"]
mod tests;
