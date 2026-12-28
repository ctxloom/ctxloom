//! The one place that makes a stream's root from a name: the worker's shared function (`worker-rules`), so that the daemon, the
//! runner and every test make the same root from the same name. A run's id (`NAME.N`) is made by the worker and arrives in the
//! daemon's order or on the command line: the runner never makes one.

use angzarr_embedded::v1::Uuid;
use run::domain::RunRoot;
use worker_ports::{RunId, WorkerName};

/// The root of the worker's stream, in the daemon's store.
pub fn worker_root(worker: &WorkerName) -> Uuid {
    Uuid::from_bytes(worker_rules::worker_root(worker.as_str()))
}

/// The root of the run's stream, in the run's own store.
pub fn run_uuid(run: &RunId) -> Uuid {
    Uuid::from_bytes(worker_rules::run_root(run.as_str()))
}

pub fn run_root(run: &RunId) -> RunRoot {
    use angzarr_embedded::markup::AggregateRoot as _;
    RunRoot::of(run_uuid(run))
}

/// The id of a command or fact of a run, made by the process: the same what and run, the same id, so that a repeat after a crash
/// decides once.
pub fn command_id(run: &RunId, what: &str) -> Uuid {
    Uuid::from_bytes(
        *uuid::Uuid::new_v5(
            &uuid::Uuid::NAMESPACE_OID,
            format!("{run}/{what}").as_bytes(),
        )
        .as_bytes(),
    )
}
