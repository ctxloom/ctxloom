//! A thread's CPU time, readable from any other thread.
//!
//! The daemon's loop runs on one thread. When a round is long (decoding a
//! huge event stream) it does not beat, and a silent loop that is burning CPU
//! is not a stuck one: a deadlock or a blocked await uses none. The health
//! thread asks this crate whether the loop thread's CPU time is still
//! advancing.
//!
//! The one place that reads a thread's CPU clock; each host has its own way
//! (a POSIX per-thread clock, a Mach thread's basic info, a Windows thread's
//! times), each in its own module, chosen by the compile target. Platform
//! cfgs live here by `scripts/os-cfg-allow.txt`: rust-support's `os` crate
//! holds no per-thread clock.

use std::io;
use std::time::Duration;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
use linux as host;
#[cfg(target_os = "macos")]
use macos as host;
#[cfg(windows)]
use windows as host;

/// Another thread's CPU time, readable from any thread.
pub trait ThreadCpu: Send + Sync {
    /// The CPU time (user and kernel) the thread has used so far. It only
    /// grows while the thread lives; an error is a thread that is gone or a
    /// host that will not say.
    fn cpu_time(&self) -> io::Result<Duration>;
}

/// The calling thread's, to be read from any other thread.
pub fn this_thread_cpu() -> io::Result<Box<dyn ThreadCpu>> {
    host::this_thread_cpu()
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
mod host {
    use super::ThreadCpu;
    use std::io;

    pub(super) fn this_thread_cpu() -> io::Result<Box<dyn ThreadCpu>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "this host has no per-thread CPU clock the daemon reads",
        ))
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
