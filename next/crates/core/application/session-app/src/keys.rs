//! The keys of the runs, as far as the reactor `runner-processes` is concerned: it takes one back.

use std::sync::Arc;

/// What takes back the key with which a runner attached, and the file that holds it. Asked twice, it does nothing the second time.
pub trait TakesBack: Send + Sync {
    /// The run of a session has its key, made if there is none: the runner that is started reads it from its file.
    fn make(&self, session: &str, run: &str) -> Result<(), String>;
    /// The process that was started for `run` has exited: the key of a run that has ended goes with its last runner.
    fn runner_gone(&self, run: &str);
    /// The run has ended: its key names it still, for what its runner has to deliver, and goes when the runner has.
    fn take_back(&self, run: &str);
    /// Every run of the session has its key taken back.
    fn take_back_session(&self, session: &str);
}

/// The host's, held by the reactor: a named type, so that the reactor holds a field and no channel or table.
#[derive(Clone)]
pub struct RunKeys(Arc<dyn TakesBack>);

impl RunKeys {
    pub fn new(keys: Arc<dyn TakesBack>) -> RunKeys {
        RunKeys(keys)
    }

    pub(crate) fn make(&self, session: &str, run: &str) -> Result<(), String> {
        self.0.make(session, run)
    }

    pub(crate) fn runner_gone(&self, run: &str) {
        self.0.runner_gone(run);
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
