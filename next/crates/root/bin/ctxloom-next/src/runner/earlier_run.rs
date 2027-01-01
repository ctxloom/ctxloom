//! What the last earlier run of a worker was prepared with, read from that run's own record: the names of its servers, for the run that
//! goes on with its conversation to tell the agent which of them is no longer there.
//!
//! The record is the run's store, kept beside the others until the worker is removed. Only names are read: a server's entry holds no
//! address, header or secret in `RunPrepared`, and none is taken from it here.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use angzarr_embedded::Payload as _;
use file_system::Fs;
use run_v2::domain::RunEvent;
use worker_host::Places;
use worker_ports::WorkerName;

/// The folders of run stores to look in, the nearest first: the place of this very run, then the places of the worker's sessions before
/// it (`NAME_2` looks in `NAME_1`), then the worker's own place.
pub(super) fn run_dirs(places: &Places, place: &WorkerName) -> Vec<PathBuf> {
    let mut names = vec![place.clone()];
    if let Some((base, number)) = place.as_str().rsplit_once('_') {
        if let (false, Ok(number)) = (base.is_empty(), number.parse::<u64>()) {
            names.extend(
                (1..number)
                    .rev()
                    .map(|k| WorkerName::from(format!("{base}_{k}"))),
            );
            names.push(WorkerName::from(base));
        }
    }
    names
        .iter()
        .filter_map(|name| places.runs_dir(name).ok())
        .collect()
}

/// The run stores in `dir` but that of `current`, the latest first: a run's number is the last part of its name.
fn stores_in(fs: &dyn Fs, dir: &Path, current: &str) -> Vec<(String, PathBuf)> {
    let Ok(entries) = fs.read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<(u64, String)> = entries
        .into_iter()
        .filter_map(|entry| {
            let name = entry.name.to_string_lossy().into_owned();
            let run = name.strip_suffix(".db")?.to_owned();
            let number = run.rsplit('.').next()?.parse::<u64>().unwrap_or(0);
            (run != current).then_some((number, run))
        })
        .collect();
    found.sort_by(|a, b| b.cmp(a));
    found
        .into_iter()
        .map(|(_, run)| {
            let file = dir.join(format!("{run}.db"));
            (run, file)
        })
        .collect()
}

/// The events of the run whose store is `file`, read as the file says them and opened for reading only; none if there is no store or it
/// cannot be read: what it says is then not known.
async fn events_in(file: &Path) -> Vec<RunEvent> {
    use angzarr_store_sqlite::sqlx::{
        self,
        sqlite::{SqliteConnectOptions, SqlitePool},
        Row as _,
    };
    use prost::Message as _;
    let Ok(pool) =
        SqlitePool::connect_with(SqliteConnectOptions::new().filename(file).read_only(true)).await
    else {
        return Vec::new();
    };
    let rows = sqlx::query(
        "SELECT page FROM events WHERE domain = 'run' AND edition = '' ORDER BY sequence",
    )
    .fetch_all(&pool)
    .await
    .unwrap_or_default();
    pool.close().await;
    rows.iter()
        .filter_map(|row| {
            angzarr_embedded::angzarr_proto::v1::EventPage::decode(
                row.get::<Vec<u8>, _>(0).as_slice(),
            )
            .ok()
        })
        .filter_map(|page| {
            angzarr_embedded::angzarr_router::page_event(&page)
                .and_then(|any| RunEvent::from_any(any).ok())
        })
        .collect()
}

/// The names of the servers that the latest run before `current` that was prepared at all was prepared with, or none if no run was.
pub(super) async fn servers_of_last_run(
    fs: &Arc<dyn Fs>,
    dirs: &[PathBuf],
    current: &str,
) -> Option<Vec<String>> {
    for dir in dirs {
        for (_, file) in stores_in(&**fs, dir, current) {
            let prepared = events_in(&file)
                .await
                .into_iter()
                .rev()
                .find_map(|e| match e {
                    RunEvent::RunPrepared(p) => {
                        Some(p.servers.iter().map(|s| s.name.clone()).collect())
                    }
                    _ => None,
                });
            if prepared.is_some() {
                return prepared;
            }
        }
    }
    None
}

/// The same, for a caller that is no task: on a thread that the runtime lends for blocking work, or on none.
pub(super) fn servers_of_last_run_blocking(
    fs: &Arc<dyn Fs>,
    dirs: &[PathBuf],
    current: &str,
) -> Option<Vec<String>> {
    let look = servers_of_last_run(fs, dirs, current);
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => runtime.block_on(look),
        Err(_) => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?
            .block_on(look),
    }
}
