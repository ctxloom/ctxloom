//! What the runner of a run and the daemon share of a run's record: whether it opens, how a held event is sent again, and the runner's log.

use std::path::Path;

use angzarr_embedded::angzarr_bus::Backoff;
use angzarr_embedded::SignedDuration;
use angzarr_store_sqlite::connect;
use angzarr_store_sqlite::sqlx::{self, Connection as _};
use file_system::Fs;
use std::sync::Arc;
use worker_ports::WorkerName;

use super::host::failed;
use crate::error::{boxed, Failure, NextError};

/// What a store that does not open is, for the person: damaged, which is the one thing that setting aside answers, or any other
/// failure (a lock that is held, a right that is missing, a full disk), which passes or is mended where it is and is never
/// answered by moving the record away. The store tells them apart itself (`StoreError::Damaged`).
pub(super) fn cannot_open(
    worker: &WorkerName,
    file: &Path,
    what: &str,
    e: angzarr_embedded::StoreError,
) -> Failure {
    match e {
        angzarr_embedded::StoreError::Damaged { .. } => boxed(NextError::RunRecordDamaged {
            worker: worker.to_string(),
            file: file.display().to_string(),
            problem: e.to_string(),
        }),
        other => failed(what, other),
    }
}

/// SQLite's primary result codes for a file that is malformed (`SQLITE_CORRUPT`) and one that is no database at all (`SQLITE_NOTADB`).
const CORRUPT: u64 = 11;

const NOT_A_DATABASE: u64 = 26;

/// Whether the record at `file` can be opened, reading only: nothing is written to it, or moved. No file is no fault. The store's
/// first read, of its schema, is where a file that is no database shows.
pub async fn check(fs: &dyn Fs, worker: &WorkerName, file: &Path) -> Result<(), Failure> {
    if !fs.exists(file).unwrap_or(false) {
        return Ok(());
    }
    let mut one = connect::reading(file, &connect::Settings::default())
        .await
        .map_err(|e| cannot_open(worker, file, "the run's record", e))?;
    // The schema is read first (a file that is no database shows there), then every page of the file is looked at: a record with one
    // bad page inside reads as one with no events otherwise, and the run could never be settled or set aside. `quick_check` reads each
    // page once and does not look up each index entry in its table: the cost is that of reading the file.
    let read = match sqlx::query("SELECT count(*) FROM sqlite_master")
        .fetch_one(&mut one)
        .await
    {
        Ok(_) => sqlx::query_scalar::<_, String>("PRAGMA quick_check(1)")
            .fetch_all(&mut one)
            .await
            .map(|lines| lines.into_iter().find(|line| line != "ok")),
        Err(e) => Err(e),
    };
    let _ = one.close().await;
    match read {
        Ok(None) => Ok(()),
        Ok(Some(problem)) => Err(boxed(NextError::RunRecordDamaged {
            worker: worker.to_string(),
            file: file.display().to_string(),
            problem,
        })),
        Err(e) => {
            let code = e
                .as_database_error()
                .and_then(|d| d.code())
                .and_then(|c| c.parse::<u64>().ok())
                .map(|c| c & 0xff);
            match code {
                Some(CORRUPT | NOT_A_DATABASE) => Err(boxed(NextError::RunRecordDamaged {
                    worker: worker.to_string(),
                    file: file.display().to_string(),
                    problem: e.to_string(),
                })),
                _ => Err(failed("the run's record", e)),
            }
        }
    }
}

/// How long angzarr waits before it sends again an event that is held because its target is away: 1 s, each wait 1.6 times the one
/// before, at most 3 s (angzarr's own curve reaches 120 s). The invariant: a runner or a daemon that comes back is sent what waited
/// for it within about 3 s, however long it was away, and nothing of ours wakes it or polls. [inferred] The value; the daemon's
/// `Settings` and the runner's [`Parts`] both carry it, and both are given this one.
pub fn held_retry() -> Backoff {
    Backoff {
        initial: SignedDuration::from_secs(1),
        multiplier: 1.6,
        max: SignedDuration::from_secs(3),
        jitter: 0.2,
    }
}

/// The runner's log, which is its own standard error: the supervisor and the person's terminal keep it.
pub fn stderr_alert() -> Arc<dyn Fn(&str) + Send + Sync> {
    Arc::new(|line| crate::tell::tell!("runner: {line}"))
}
