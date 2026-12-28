//! Finding an agent that a dead runner left behind, and ending it, before another is started.
//!
//! The program's own files in the worker's home say which processes it ran ([`RunningAgents`]), each by number and the start
//! of its process. The host ends each one only if the number **and** the start still say the same process; a process that
//! merely has the number is left alone ([`Ended::Another`]), and one that is gone needs nothing ([`Ended::Gone`]).
//!
//! Two things are errors and never "none": files that cannot be read or are not the shape the adapter knows ("I cannot
//! tell whether an agent still runs"), and a process that cannot be ended (an error with its number). Every claim is
//! tried before an error is returned, so one that cannot be ended does not keep the others running.

use std::fmt;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use coded_diagnostic::{Arg, Diagnostic};
use engine_ports::{CannotTell, RunningAgents};
use worker_ports::{CannotEnd, Ended, Ending, Process};

/// What was done to one process that the program's files named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Left {
    pub process: Process,
    pub what: Ended,
}

/// Why a worker's leftovers are not known to be gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Leftover {
    /// The files are damaged or unknown: whether an agent runs cannot be told.
    CannotTell(CannotTell),
    /// An agent runs and could not be ended.
    CannotEnd(CannotEnd),
}

impl Diagnostic for Leftover {
    fn code(&self) -> &str {
        match self {
            Leftover::CannotTell(e) => e.code(),
            Leftover::CannotEnd(e) => e.code(),
        }
    }
    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            Leftover::CannotTell(e) => e.args(),
            Leftover::CannotEnd(e) => e.args(),
        }
    }
}
impl fmt::Display for Leftover {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}
impl std::error::Error for Leftover {}

/// Finds and ends the agents of a worker that its dead runner left.
pub struct Leftovers {
    running: Arc<dyn RunningAgents>,
    ending: Arc<dyn Ending>,
}

impl Leftovers {
    pub fn new(running: Arc<dyn RunningAgents>, ending: Arc<dyn Ending>) -> Leftovers {
        Leftovers { running, ending }
    }

    /// Ends every agent that the files in `home` name and that still runs, each given `grace` to go, and answers what was
    /// found of each. Call it before a new agent is started in the worker.
    pub fn end_all(&self, home: &Path, grace: Duration) -> Result<Vec<Left>, Leftover> {
        let claims = self.running.running(home).map_err(Leftover::CannotTell)?;
        let mut done = Vec::new();
        let mut first_failure = None;
        for claim in claims {
            let process = Process {
                pid: claim.pid,
                started: claim.started,
                place: claim.place,
            };
            match self.ending.end(&process, grace) {
                Ok(what) => done.push(Left { process, what }),
                Err(error) => {
                    first_failure.get_or_insert(Leftover::CannotEnd(error));
                }
            }
        }
        match first_failure {
            None => Ok(done),
            Some(error) => Err(error),
        }
    }
}
