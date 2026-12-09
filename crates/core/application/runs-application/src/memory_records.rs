//! The run records in memory, for the tests of every crate that builds a
//! [`crate::RunGate`] over them: the same atomic first-issue-wins write the
//! store makes, kept in a map.

use std::collections::BTreeMap;
use std::sync::Mutex;

use angzarr_coordinator::angzarr_ports::BoxFuture;
use run_ports::TokenDigest;

use crate::run_gate::{Issued, RunRecord, RunRecords};

/// Runs by id.
#[derive(Default)]
pub struct MemoryRunRecords {
    runs: Mutex<BTreeMap<String, RunRecord>>,
}

impl MemoryRunRecords {
    /// `record` as the record of the run `run` (UUID text).
    pub fn launched(&self, run: &str, record: RunRecord) {
        self.lock().insert(run.to_string(), record);
    }

    /// The record of `run` as it stands.
    pub fn get(&self, run: &str) -> Option<RunRecord> {
        self.lock().get(run).cloned()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<String, RunRecord>> {
        self.runs.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl RunRecords for MemoryRunRecords {
    fn record<'a>(&'a self, run: &'a str) -> BoxFuture<'a, Option<RunRecord>> {
        Box::pin(async move { self.get(run) })
    }

    fn issue<'a>(&'a self, run: &'a str, digest: TokenDigest) -> BoxFuture<'a, Issued> {
        Box::pin(async move {
            match self.lock().get_mut(run) {
                Some(record) if record.attach.is_none() => {
                    record.attach = Some(digest);
                    Issued::Recorded
                }
                _ => Issued::Already,
            }
        })
    }
}
