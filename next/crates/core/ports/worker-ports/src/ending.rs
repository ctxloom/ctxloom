use std::fmt;
use std::time::Duration;

use coded_diagnostic::{Arg, Diagnostic};

use crate::ids::Process;

/// An agent could not be ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CannotEnd {
    pub pid: u32,
    pub ext_err_txt: String,
}

impl Diagnostic for CannotEnd {
    fn code(&self) -> &str {
        coded_diagnostic::code!("cannot-end")
    }
    fn args(&self) -> Vec<(&str, Arg)> {
        vec![
            ("pid", Arg::Uint(u64::from(self.pid))),
            ("ext_err_txt", self.ext_err_txt.as_str().into()),
        ]
    }
}
impl fmt::Display for CannotEnd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}
impl std::error::Error for CannotEnd {}

/// A process could not be identified by its number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CannotIdentify {
    pub pid: u32,
    pub ext_err_txt: String,
    /// The process is gone: no process has that number (it exited, and was reaped, before it was looked at). That is a thing known, not
    /// a failure to tell: for an agent that this runner started itself, the start goes on and its exit is read.
    pub gone: bool,
}

/// What stands as the start of a process that was gone when it was to be identified: no start time that any process has, so that a
/// later run that finds this number finds `Gone`, or `Another` for a process that took the number, and never takes it for a living one.
pub const GONE_START: &str = "gone";

impl Diagnostic for CannotIdentify {
    fn code(&self) -> &str {
        coded_diagnostic::code!("cannot-identify")
    }
    fn args(&self) -> Vec<(&str, Arg)> {
        vec![
            ("pid", Arg::Uint(u64::from(self.pid))),
            ("ext_err_txt", self.ext_err_txt.as_str().into()),
        ]
    }
}
impl fmt::Display for CannotIdentify {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}
impl std::error::Error for CannotIdentify {}

/// What an attempt to end a leftover found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// The process was there with that number and start, and it and everything it started have exited.
    Ended,
    /// No process has that number any more (or it had exited already): nothing was signalled.
    Gone,
    /// A process has that number, with another start: it is not the agent, and nothing was signalled to it.
    Another,
}

/// Done by the host: end a leftover agent with everything it started. Only if the number **and** the start time still say the same process.
pub trait Ending: Send + Sync {
    /// The process that has `pid` now, by number and start, for an agent that this runner started itself (a child that is not
    /// reaped cannot have lost its number to another process).
    fn identify(&self, pid: u32) -> Result<Process, CannotIdentify>;

    /// End `left` and everything it started: asked to stop, `grace` to go in total, then killed. The identity is checked
    /// by number and start time and holds between the check and each signal (a process that takes the number in between
    /// is not signalled). A process that cannot be ended is an error with its number, never a silent success.
    fn end(&self, left: &Process, grace: Duration) -> Result<Ended, CannotEnd>;

    /// End a process that this runner started and could not identify (review 10): at once, with what it started. The runner is its
    /// parent and has not waited for it, so its number is its own and no start time need be checked. The default cannot, and says so.
    fn end_started(&self, pid: u32) -> Result<Ended, CannotEnd> {
        Err(CannotEnd {
            pid,
            ext_err_txt: "this ending cannot end a process that it cannot identify".to_owned(),
        })
    }
}
