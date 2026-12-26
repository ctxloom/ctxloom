//! A process, told by number and start time, never by number alone, and the file that says which one a program is.

use std::io;
use std::path::Path;

use file_system::{Fs, Perms};
use os::Mode;
use seat_ports::Process;

/// The start time in a line of `/proc/<pid>/stat`: the 22nd field. The name in the second field is in brackets and may
/// hold spaces and brackets, so the fields are counted from the last closing bracket.
fn started_in(stat: &str) -> Option<String> {
    let after_name = &stat[stat.rfind(')')? + 1..];
    after_name.split_whitespace().nth(19).map(str::to_string)
}

/// Who the process with this number is now, if there is one.
pub fn identity_of(fs: &dyn Fs, pid: u32) -> Option<Process> {
    let stat = fs
        .read_to_string(Path::new(&format!("/proc/{pid}/stat")))
        .ok()?;
    Some(Process {
        pid,
        started: started_in(&stat)?,
        place: String::new(),
    })
}

/// Whether `who` still lives: the number is in use and its start time is the same.
pub fn lives(fs: &dyn Fs, who: &Process) -> bool {
    identity_of(fs, who.pid).is_some_and(|now| now.started == who.started)
}

/// Sends `signal` to `who`, only if the number is still that process. False if it is not (or is gone): nothing is sent.
pub fn signal(fs: &dyn Fs, who: &Process, signal: i32) -> io::Result<bool> {
    if !lives(fs, who) {
        return Ok(false);
    }
    let pid = i32::try_from(who.pid).map_err(io::Error::other)?;
    // SAFETY: kill takes two integers and touches no memory of ours.
    match unsafe { libc::kill(pid, signal) } {
        0 => Ok(true),
        _ => match io::Error::last_os_error() {
            e if e.raw_os_error() == Some(libc::ESRCH) => Ok(false),
            e => Err(e),
        },
    }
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
