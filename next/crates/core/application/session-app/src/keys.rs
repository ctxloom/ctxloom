//! The keys of the runs, as far as the reactor `runner-processes` is concerned: it takes one back.

use std::sync::Arc;

use crate::runners::{RunnerStart, Runners};

/// Whether `next` is the run that goes on, after a typed clear, in the process of `run`: the first run of the next session of the same
/// worker. A runner says it, and the daemon makes a key for no other name than this one.
pub fn goes_on_in_the_next_session(run: &str, next: &str) -> bool {
    fn parts(run: &str) -> Option<(&str, u64, u64)> {
        let (session, m) = run.rsplit_once('.')?;
        let (worker, n) = session.rsplit_once('.')?;
        Some((worker, n.parse().ok()?, m.parse().ok()?))
    }
    match (parts(run), parts(next)) {
        (Some((worker, n, _)), Some((other, next_n, first))) => {
            worker == other && next_n == n + 1 && first == 1
        }
        _ => false,
    }
}

/// What takes back the key with which a runner attached, and the file that holds it. Asked twice, it does nothing the second time.
pub trait TakesBack: Send + Sync {
    /// The run of a session has its key, made if there is none: the runner that is started reads it from its file.
    fn make(&self, session: &str, run: &str) -> Result<String, String>;
    /// The process that was started for `run` has exited: the key of a run that has ended goes with its last runner.
    fn runner_gone(&self, run: &str);
    /// The runner that settled `run` has exited: as above, and if the run has not ended and nobody holds the lock, that runner was lost
    /// too, which is told as a fact. (The loss of any other runner is told by the daemon's look at the lock, once.)
    fn settler_gone(&self, run: &str);
    /// The run has ended: its key names it still, for what its runner has to deliver, and goes when the runner has.
    fn take_back(&self, run: &str);
    /// Every run of the session has its key taken back.
    fn take_back_session(&self, session: &str);
}

/// The host's, held by the reactor: a named type, so that the reactor holds a field and no channel or table. It is the means by which the
/// reactor acts on the host: the keys of the runs, and the processes of their runners.
#[derive(Clone)]
pub struct RunKeys(Arc<dyn TakesBack>, Arc<dyn Runners>);

impl RunKeys {
    pub fn new(keys: Arc<dyn TakesBack>, runners: Arc<dyn Runners>) -> RunKeys {
        RunKeys(keys, runners)
    }

    pub(crate) fn start(
        &self,
        start: &RunnerStart,
        exited: Box<dyn FnOnce() + Send>,
    ) -> Result<(), String> {
        self.1.start(start, exited)
    }

    pub(crate) fn end(&self, session: &str, run: &str) -> Result<bool, String> {
        self.1.end(session, run)
    }

    pub(crate) fn make(&self, session: &str, run: &str) -> Result<String, String> {
        self.0.make(session, run)
    }

    pub(crate) fn runner_gone(&self, run: &str) {
        self.0.runner_gone(run);
    }

    pub(crate) fn settler_gone(&self, run: &str) {
        self.0.settler_gone(run);
    }

    pub(crate) fn take_back(&self, run: &str) {
        self.0.take_back(run);
    }

    pub(crate) fn take_back_session(&self, session: &str) {
        self.0.take_back_session(session);
    }
}

impl std::fmt::Debug for RunKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RunKeys")
    }
}

#[cfg(test)]
#[path = "keys.test.rs"]
mod tests;
