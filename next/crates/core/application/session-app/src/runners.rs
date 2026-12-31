//! The host's part of the reactor `runner-processes`: starting a runner as a process of its own, and ending one. A named type, so that the
//! reactor holds a field and no channel or table; what the host holds of the processes it started is its own.

/// A runner to be started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunnerStart {
    pub session: String,
    pub run: String,
    /// The file that holds the run's key and the door's address: the runner is given where it is, and looks nowhere else.
    pub record: String,
    /// Until when the start is waited for, in seconds of ctxloom's clock; `0` for none.
    pub until: i64,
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
    /// Ends the runner that holds the lock of `session`, and the process that was started for `run` if it has not exited, with all they
    /// started, by what stands in the lock and by what was started, and returns when they are gone: the run is over only then, so that a
    /// daemon killed meanwhile has the wish to end given again, and an end that fails is tried again. Ending twice does nothing. Says
    /// whether a runner of `run` ever held the lock or made a store: only a run for which none did can be said never to have come. `Err`
    /// says why a process is still there.
    fn end(&self, session: &str, run: &str) -> Result<bool, String>;
    /// Whether nobody holds the lock of `session`'s runner now. `false` also where this host cannot tell.
    fn lock_is_free(&self, _session: &str) -> bool {
        false
    }
    /// Whether a runner of `run` has taken the lock of `session`: what it says of itself beside the lock names the run. A runner that is
    /// not yet there is not lost; one that has taken the lock and let go of it is. `true` where this host cannot tell.
    fn runner_took_lock(&self, _session: &str, _run: &str) -> bool {
        true
    }
    /// A start of `run` is made, and its runner is not begun: a record of `session`'s lock that names `run` while the lock is free was
    /// written early (by a hook) for a run that never began, and is taken away, so that it is not taken for a runner that was lost.
    fn forget_stale_record(&self, _session: &str, _run: &str) {}
    /// The file where what a runner of `session` says of itself stands (its log), when this host knows it: what a person reads when a
    /// session has given up because its runners kept vanishing.
    fn runner_log(&self, _session: &str) -> Option<String> {
        None
    }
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

    fn end(&self, _: &str, _: &str) -> Result<bool, String> {
        Ok(false)
    }
}
