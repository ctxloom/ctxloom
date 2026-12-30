//! The host's part of the reactor `runner-processes`: starting a runner as a process of its own, and ending one. A named type, so that the
//! reactor holds a field and no channel or table; what the host holds of the processes it started is its own.

use std::sync::Arc;

/// A runner to be started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunnerStart {
    pub session: String,
    pub run: String,
    /// Where the agent works. Empty for a runner that settles: it begins nothing, and the host gives it the place it is started in.
    pub directory: String,
    /// The runner is told that the run is lost: it settles it, and begins nothing.
    pub settles: bool,
}

/// What starts and ends the runners, on this machine.
pub trait Runners: Send + Sync {
    /// Begins a runner as a process that outlives the daemon, and returns: what comes of it is a fact that the runner or the daemon's
    /// look at the runner's lock records. `Err` says why it could not be started.
    /// `exited` is called once when that process has exited, however it went.
    fn start(&self, start: &RunnerStart, exited: Box<dyn FnOnce() + Send>) -> Result<(), String>;
    /// Ends the runner that holds the lock of `session`, and all it started, by what stands in that lock. Ending twice does nothing.
    fn end(&self, session: &str, run: &str);
    /// Blocks until nobody holds the lock of `session`'s runner, which the system lets go of the moment its holder is gone, however it
    /// went (nothing polls). `false`: this host cannot tell, and the loss of a runner is not noticed.
    fn wait_until_free(&self, _session: &str) -> bool {
        false
    }
}

/// A host that starts and ends nothing: for an application that serves no child.
pub struct NoRunners;

impl Runners for NoRunners {
    fn start(&self, _: &RunnerStart, _: Box<dyn FnOnce() + Send>) -> Result<(), String> {
        Ok(())
    }

    fn end(&self, _: &str, _: &str) {}
}

/// The host's, held by the reactor.
#[derive(Clone)]
pub struct RunnerHost(Arc<dyn Runners>);

impl RunnerHost {
    pub fn new(runners: Arc<dyn Runners>) -> RunnerHost {
        RunnerHost(runners)
    }

    pub(crate) fn start(
        &self,
        start: &RunnerStart,
        exited: Box<dyn FnOnce() + Send>,
    ) -> Result<(), String> {
        self.0.start(start, exited)
    }

    pub(crate) fn end(&self, session: &str, run: &str) {
        self.0.end(session, run);
    }
}

impl std::fmt::Debug for RunnerHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RunnerHost")
    }
}
