//! A process, told by number and start time, never by number alone (what worker-host's ending says, held by its descriptor),
//! and the file that says which one a program is.

use std::io;
use std::path::Path;
use std::sync::Arc;

use file_system::{Fs, Perms};
use os::Mode;
use worker_host::{HostEnding, Pinned};
use worker_ports::{Ending, Process};

/// Who the process with this number is now, if there is one: told by worker-host's ending, the one place that reads it.
pub fn identity_of(fs: &Arc<dyn Fs>, pid: u32) -> Option<Process> {
    HostEnding::new(Arc::clone(fs)).identify(pid).ok()
}

/// The process `who` names, held fast, if it is there with the start time that was named. Every signal goes through the
/// hold: it reaches that process or none, however the number is used meanwhile.
pub fn hold(fs: &Arc<dyn Fs>, who: &Process) -> Option<Pinned> {
    Pinned::open(Arc::clone(fs), who).ok().flatten()
}

/// Whether `who` still lives: the number is in use by that process, not by another with the same number.
pub fn lives(fs: &Arc<dyn Fs>, who: &Process) -> bool {
    hold(fs, who).is_some()
}

/// The record of a process: its number and start time, in a file only its owner reads.
pub fn write_record(fs: &dyn Fs, path: &Path, who: &Process) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs.create_dir_all(dir, Mode::from_bits(0o700))?;
    }
    fs.write_atomic(
        path,
        format!("{}\n{}\n", who.pid, who.started).as_bytes(),
        Perms::Exact(Mode::PRIVATE_FILE),
    )
}

/// The process a record names; none for no file or one that is no record.
pub fn read_record(fs: &dyn Fs, path: &Path) -> Option<Process> {
    let text = fs.read_to_string(path).ok()?;
    let mut lines = text.lines();
    Some(Process {
        pid: lines.next()?.parse().ok()?,
        started: lines.next()?.to_string(),
        place: String::new(),
    })
}

#[cfg(test)]
#[path = "process.test.rs"]
mod tests;
