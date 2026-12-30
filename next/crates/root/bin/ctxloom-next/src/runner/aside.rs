//! `ctxloom worker set-aside-record NAME`: the run records of a worker that cannot be opened are moved beside where they lay, as they
//! are (a move changes no byte of them), under a name that no earlier one has, and their place is told. Nothing is deleted. Only the
//! person's command makes it: no tool of the agent's door does, and the daemon is not asked.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use file_system::Fs;
use worker_host::{FileLocks, Places};
use worker_ports::{RunnerLock as _, WorkerName};

use super::store;
use crate::error::{boxed, Failure, NextError};

pub use worker_host::aside::Moved;

fn failed(worker: &WorkerName, why: impl std::fmt::Display) -> Failure {
    boxed(NextError::SetAsideFailed {
        worker: worker.to_string(),
        why: why.to_string(),
    })
}

/// Sets aside every record of `worker` that cannot be opened for being damaged, and tells where each went. A worker whose runner holds the worker's lock
/// is refused: what runs holds its record, and the lock is held by this command while it moves. A record that fails to open for another reason (a lock, a right, a full disk) is not
/// damaged, and is left where it is.
pub async fn set_aside(
    shared: &Arc<dyn Fs>,
    places: &Places,
    worker: &WorkerName,
) -> Result<Vec<Moved>, Failure> {
    let fs: &dyn Fs = shared.as_ref();
    let runs = places.runs_dir(worker).map_err(boxed)?;
    let locks = FileLocks::new(places.clone(), Arc::clone(shared));
    // The lock is taken for the move, not only looked at: a run that starts in between finds it held, and no record is moved under it.
    let _held = match locks.take(worker) {
        Ok(held) => held,
        Err(worker_ports::Taken::ByAnother { .. }) => {
            return Err(boxed(NextError::SetAsideInUse {
                worker: worker.to_string(),
            }))
        }
        Err(other) => return Err(failed(worker, other)),
    };
    let mut files: Vec<PathBuf> = fs
        .read_dir(&runs)
        .map_err(|e| failed(worker, e))?
        .into_iter()
        .filter(|e| e.name.to_string_lossy().ends_with(".db"))
        .map(|e| runs.join(e.name))
        .collect();
    files.sort();
    let mut moved = Vec::new();
    for file in files {
        let told = store::check(fs, worker, &file).await;
        let Err(failure) = told else { continue };
        if failure.code() != coded_diagnostic::code!("run-record-damaged") {
            // Not damaged: setting it aside would mend nothing.
            return Err(failure);
        }
        // One implementation, the daemon's too: the file and what is beside it, under a name that no earlier one has.
        let done = worker_host::aside::move_aside(fs, &file).map_err(|e| failed(worker, e))?;
        moved.push(done);
    }
    if moved.is_empty() {
        return Err(boxed(NextError::NothingDamaged {
            worker: worker.to_string(),
        }));
    }
    Ok(moved)
}

#[cfg(test)]
#[path = "aside.test.rs"]
mod tests;
