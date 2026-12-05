//! A daemon that holds the store and does not answer its health check (its
//! loop is stalled) cannot be asked to stop: `daemon stop` waits out a grace
//! in case it answers again, then kills its process (owner ruling D14c,
//! 2026-12-04: the pid is killed, the process's identity is not verified).
//!
//! The waiting, the kill and the look at whether the process is gone are
//! handed in, so a test drives the grace on a clock of its own and never
//! waits it out.

use std::time::Duration;

/// How long a daemon that does not answer is given to answer again before
/// its process is killed.
pub(crate) const GRACE: Duration = Duration::from_secs(10);

/// How often the daemon is looked at within the grace, and the process
/// within the grace after the kill.
pub(crate) const LOOK_EVERY: Duration = Duration::from_millis(500);

/// How a stalled daemon is waited on and ended.
pub(crate) struct Means<'a> {
    /// Whether the daemon still does not answer.
    pub stalled: &'a dyn Fn() -> bool,
    /// Let `Duration` pass.
    pub wait: &'a dyn Fn(Duration),
    /// Kill the process with this id.
    pub kill: &'a dyn Fn(u32) -> Result<(), String>,
    /// Whether the process with this id has exited.
    pub gone: &'a dyn Fn(u32) -> bool,
}

/// What came of a stalled daemon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// It answered again within the grace: it is asked to stop as any.
    Recovered,
    /// Its process was killed and has exited.
    Killed,
    /// Its process could not be killed, or is still there after the kill.
    Survived,
}

/// Wait out `grace` on the daemon of process `pid`, then kill it.
pub(crate) fn end(pid: u32, grace: Duration, means: &Means<'_>) -> Ended {
    let mut waited = Duration::ZERO;
    while waited < grace {
        if !(means.stalled)() {
            return Ended::Recovered;
        }
        (means.wait)(LOOK_EVERY);
        waited += LOOK_EVERY;
    }
    if !(means.stalled)() {
        return Ended::Recovered;
    }
    if (means.kill)(pid).is_err() {
        return Ended::Survived;
    }
    let mut waited = Duration::ZERO;
    while waited < grace {
        if (means.gone)(pid) {
            return Ended::Killed;
        }
        (means.wait)(LOOK_EVERY);
        waited += LOOK_EVERY;
    }
    match (means.gone)(pid) {
        true => Ended::Killed,
        false => Ended::Survived,
    }
}

#[cfg(test)]
#[path = "stalled.test.rs"]
mod tests;
