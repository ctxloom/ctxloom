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

/// What SQLite keeps beside a store in WAL, which goes with it.
const COMPANIONS: [&str; 3] = ["-wal", "-shm", "-journal"];

/// Where a record was moved to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    pub from: PathBuf,
    pub to: PathBuf,
}

fn failed(worker: &WorkerName, why: impl std::fmt::Display) -> Failure {
    boxed(NextError::SetAsideFailed {
        worker: worker.to_string(),
        why: why.to_string(),
    })
}

/// The name that `file` is set aside under: the file's own name, `.set-aside-` and the first number that no file of the folder,
/// with or without its companions, has taken. Not ending in `.db`, so that no run of the worker is read from it.
fn free_name(fs: &dyn Fs, file: &Path) -> PathBuf {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    (1_u32..)
        .map(|n| file.with_file_name(format!("{name}.set-aside-{n}")))
        .find(|candidate| {
            let taken = |extra: &str| {
                let mut with = candidate.clone().into_os_string();
                with.push(extra);
                fs.exists(Path::new(&with)).unwrap_or(true)
            };
            !taken("") && COMPANIONS.iter().all(|c| !taken(c))
        })
        .expect("a number is free")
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
        let to = free_name(fs, &file);
        fs.rename_noreplace(&file, &to)
            .map_err(|e| failed(worker, e))?;
        for extra in COMPANIONS {
            let (mut from, mut onto) = (file.clone().into_os_string(), to.clone().into_os_string());
            from.push(extra);
            onto.push(extra);
            let (from, onto) = (PathBuf::from(from), PathBuf::from(onto));
            if fs.exists(&from).unwrap_or(false) {
                fs.rename_noreplace(&from, &onto)
                    .map_err(|e| failed(worker, e))?;
            }
        }
        moved.push(Moved { from: file, to });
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
