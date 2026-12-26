//! The process seam: a started command's three pipes and its handle, whatever
//! runs it (the host, a container's CLI). A child's engine converses over the
//! pipes it is handed and ends the process through the handle, so it neither
//! spawns nor knows where the process runs.

use std::fmt;
use std::io::{Read, Write};
use std::sync::Arc;
use std::time::Duration;

use coded_diagnostic::{Arg, Diagnostic};

use crate::Exit;

/// How a process ended, and what it said as it did: the start of its stderr,
/// or why it never ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waited {
    pub exit: Exit,
    pub detail: String,
}

/// Why a process could not be asked about or ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProcessError {
    /// The look, the wait or the ending failed at the system.
    Io { error: String },
}

impl fmt::Display for ProcessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for ProcessError {
    fn code(&self) -> &str {
        match self {
            ProcessError::Io { .. } => run_ports_code!("process-io"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            ProcessError::Io { error } => vec![("error", error.as_str().into())],
        }
    }
}

/// One value of every error of this module, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn diagnostic_samples() -> Vec<Box<dyn Diagnostic>> {
    vec![Box::new(ProcessError::Io {
        error: "Broken pipe (os error 32)".to_string(),
    })]
}

/// A started process, waited on and ended from any thread: the handle the
/// launcher returns beside the pipes. Ending it ends the process's whole
/// tree, and whatever else the launcher opened for it (a container, a
/// listener) goes with it.
pub trait ProcessControl: Send + Sync {
    /// The process's id, from the spawn (none: 0).
    fn pid(&self) -> u32;

    /// How it ended if it has (the same answer ever after), without waiting.
    fn try_wait(&self) -> Result<Option<Waited>, ProcessError>;

    /// Wait for it to end. Free for [`terminate`](Self::terminate) and
    /// [`kill`](Self::kill) from another thread meanwhile.
    fn wait(&self) -> Result<Waited, ProcessError>;

    /// Ask it to stop, give it `grace` to exit, then kill what is left.
    fn terminate(&self, grace: Duration) -> Result<(), ProcessError>;

    /// Kill it at once. Idempotent.
    fn kill(&self) -> Result<(), ProcessError>;
}

/// A started command: the pipes the caller drives, and the handle that ends
/// it. Dropping `stdin` is the process's end of input. The caller reads BOTH
/// outputs (or drops one): a process that fills a pipe no one reads blocks
/// writing it.
pub struct PipedProcess {
    /// What the caller writes, the process reads.
    pub stdin: Box<dyn Write + Send>,
    /// What the process writes to its stdout.
    pub stdout: Box<dyn Read + Send>,
    /// What the process writes to its stderr.
    pub stderr: Box<dyn Read + Send>,
    pub process: Arc<dyn ProcessControl>,
}

impl fmt::Debug for PipedProcess {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PipedProcess")
            .field("pid", &self.process.pid())
            .finish_non_exhaustive()
    }
}

/// The handle of a process that never ran: it is over from the start, with
/// no exit and the reason as its detail, and there is nothing to end.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NeverStarted {
    detail: String,
}

#[cfg(any(test, feature = "test-support"))]
impl NeverStarted {
    pub fn because(detail: &str) -> NeverStarted {
        NeverStarted {
            detail: detail.to_string(),
        }
    }

    fn waited(&self) -> Waited {
        Waited {
            exit: Exit {
                code: None,
                signal: None,
            },
            detail: self.detail.clone(),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl ProcessControl for NeverStarted {
    fn pid(&self) -> u32 {
        0
    }

    fn try_wait(&self) -> Result<Option<Waited>, ProcessError> {
        Ok(Some(self.waited()))
    }

    fn wait(&self) -> Result<Waited, ProcessError> {
        Ok(self.waited())
    }

    fn terminate(&self, _: Duration) -> Result<(), ProcessError> {
        Ok(())
    }

    fn kill(&self) -> Result<(), ProcessError> {
        Ok(())
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PipedProcess {
    /// Pipes with nothing on them and a process that never ran, for a fake
    /// launcher whose children are scripted.
    pub fn never_started(detail: &str) -> PipedProcess {
        PipedProcess {
            stdin: Box::new(std::io::sink()),
            stdout: Box::new(std::io::empty()),
            stderr: Box::new(std::io::empty()),
            process: Arc::new(NeverStarted::because(detail)),
        }
    }
}

#[cfg(test)]
#[path = "process.test.rs"]
mod tests;
