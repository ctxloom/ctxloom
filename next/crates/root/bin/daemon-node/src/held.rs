//! What a runner says of itself beside its lock: its process (number and start time) and the run it serves, written once it holds the
//! lock. The daemon, which may be another one than the one that started the runner, ends a runner that hangs by it; a record is believed
//! only for the process that has that number and that start time. `[inferred]` The page says it stands in the lock; a file that is
//! replaced would take the lock with it, so it is a file beside the lock.

use std::sync::Arc;

use file_system::Fs;
use worker_host::Places;
use worker_ports::{Ending as _, Process, WorkerName};

/// The name that a session has among the worker's files: a dot is the separator of a session's number, and a file's name has none.
pub fn place_of(session: &str) -> WorkerName {
    WorkerName::from(session.replace('.', "_"))
}

/// This process, and `run`, as the holder of the lock of `worker`.
pub fn record(
    fs: &Arc<dyn Fs>,
    places: &Places,
    worker: &WorkerName,
    run: &str,
) -> std::io::Result<()> {
    let me = worker_host::HostEnding::new(Arc::clone(fs))
        .identify(std::process::id())
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    let file = places
        .runner_process(worker)
        .map_err(std::io::Error::other)?;
    fs.write_atomic(
        &file,
        format!("{}\n{}\n{run}\n", me.pid, me.started).as_bytes(),
        file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
    )
}

/// The process that wrote itself as the holder of the lock of `worker`, and the run it serves; none for no record or a damaged one.
pub fn holder(fs: &dyn Fs, places: &Places, worker: &WorkerName) -> Option<(Process, String)> {
    let text = fs
        .read_to_string(&places.runner_process(worker).ok()?)
        .ok()?;
    let mut lines = text.lines();
    let pid = lines.next()?.parse().ok()?;
    let started = lines.next()?.to_owned();
    let run = lines.next()?.to_owned();
    Some((
        Process {
            pid,
            started,
            place: String::new(),
        },
        run,
    ))
}

#[cfg(test)]
#[path = "held.test.rs"]
mod tests;
