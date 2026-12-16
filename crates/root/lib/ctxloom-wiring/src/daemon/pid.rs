//! Signalling a process by its pid and asking whether it has exited: the
//! one path `daemon stop` and the supervisor take to end a daemon process
//! (owner ruling D14c: the pid is killed, the process's identity is not
//! verified).
//!
//! The programs are `kill` and `ps`, looked for in the standard places first and only then on the
//! process's `PATH`: a daemon's environment is its spawner's `PATH` alone, and one without them could
//! neither signal a server nor tell that it had gone.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// Where `kill` and `ps` are looked for before the process's `PATH`.
const STANDARD: [&str; 2] = ["/usr/bin", "/bin"];

/// Where `name` is run from, in order: the standard places, then the bare name, which [`Command`]
/// looks up on the process's own `PATH`.
fn candidates(name: &str) -> impl Iterator<Item = PathBuf> + '_ {
    STANDARD
        .iter()
        .map(move |dir| Path::new(dir).join(name))
        .chain(std::iter::once(PathBuf::from(name)))
}

/// Run `name` with `args` from the first of its [`candidates`] that exists: one that is not found is
/// passed over, any other outcome is the answer.
fn run(name: &str, args: &[&str]) -> io::Result<Output> {
    let mut missing = io::Error::from(io::ErrorKind::NotFound);
    for program in candidates(name) {
        match Command::new(&program)
            .args(args)
            .stdin(Stdio::null())
            .output()
        {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                missing = io::Error::new(e.kind(), format!("{}: {e}", program.display()));
            }
            answer => return answer,
        }
    }
    Err(missing)
}

/// Send `signal` (`-TERM`, `-KILL`) to the process `pid` with `kill`; why it
/// could not be sent otherwise (unix; elsewhere there is no `kill`).
pub(crate) fn signal(signal: &str, pid: u32) -> Result<(), String> {
    // `kill` reads its pid as a signed `pid_t`: 0 names the caller's own process group, and a value
    // past `i32::MAX` wraps negative (`u32::MAX` is -1, every process the user may signal). Only a
    // positive `pid_t` names one process, so nothing else is ever handed to `kill`.
    if pid == 0 || i32::try_from(pid).is_err() {
        return Err(format!("{pid} names no single process"));
    }
    let out = run("kill", &[signal, &pid.to_string()]).map_err(|e| e.to_string())?;
    out.status
        .success()
        .then_some(())
        .ok_or_else(|| out.status.to_string())
}

/// Whether the process `pid` has exited: `ps` knows none, or says it is a
/// zombie, which has exited and waits only for its parent to collect it.
pub(crate) fn exited(pid: u32) -> bool {
    run("ps", &["-o", "stat=", "-p", &pid.to_string()]).is_ok_and(|out| {
        let state = String::from_utf8_lossy(&out.stdout);
        state.trim().is_empty() || state.trim_start().starts_with('Z')
    })
}

#[cfg(test)]
#[path = "pid.test.rs"]
mod tests;
