//! The launcher of an agent that works in a box: what the runner's body launches through, in place of the host's. Whatever is not the
//! agent itself (a turn's command, a terminal, the look for a program) is the host's launcher's; the agent's own command is put into the
//! box that the run's setup describes, and what the body holds of it is the box: its pipes, the process of the runtime's client that is
//! attached to it, and its end by its name.
//!
//! The setup is made by whoever reads the start (the reader of the launch), and shared with this as what a role brings is: a launch that
//! finds none is a launch on the host.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use container_ports::{AgentBox, ContainerRuntime, RunningBox};
use engine_ports::{
    Exit, LaunchFailure, Limits, PipedProcess, ProcessControl, ProcessError, ProgramNotFound,
    RunnerLauncher, Running, TurnCommand, Waited,
};

/// A box that is made for the command, ready to be started: what it is made of, and what is done when it has ended.
pub(crate) struct Started {
    pub agent: AgentBox,
    pub runtime: Arc<dyn ContainerRuntime>,
    /// Done once, when the box has ended: what was made for it alone (its way out) goes.
    pub after: Box<dyn FnOnce() + Send>,
    /// Called once the runtime has answered to the start of the box, whether it started or not: the start is over. True if the request
    /// was broken off meanwhile, and the box is then ended by its name.
    pub launched: Box<dyn FnOnce() -> bool + Send>,
}

/// What an agent's box is made of, which only the one who reads the start knows. Everything that is made for a box (its tree, its network,
/// its proxy) is made by [`BoxStart::start`], so that a start that fails there is a start that did not happen, with its words.
pub(crate) trait BoxStart: Send + Sync {
    /// The program of `command` as the box finds it.
    fn program(&self, command: &TurnCommand) -> String;
    /// Makes what the box needs and describes it for `command`: the names of its environment are the ones that this lends it, and no
    /// other of `command`'s reaches it.
    fn start(&self, command: &TurnCommand) -> Result<Started, String>;
    /// The box was started and is running: a moment for a test to break the request off at (nothing in production).
    fn box_started(&self) {}
    /// The end of the request: what is left of what was made for it is taken away, and what the person is told of it is returned.
    fn end(&self) -> Vec<String>;
}

/// The cell that the reader of the launch fills and the launcher looks in.
pub(crate) type SharedSetup = Arc<OnceLock<Arc<dyn BoxStart>>>;

pub(crate) struct BoxLauncher {
    host: Arc<dyn RunnerLauncher>,
    setup: SharedSetup,
}

impl BoxLauncher {
    pub(crate) fn over(host: Arc<dyn RunnerLauncher>, setup: SharedSetup) -> BoxLauncher {
        BoxLauncher { host, setup }
    }
}

fn not_started(detail: String) -> LaunchFailure {
    LaunchFailure {
        deterministic: true,
        detail,
    }
}

impl RunnerLauncher for BoxLauncher {
    fn launch(
        &self,
        command: &TurnCommand,
        limits: &Limits,
    ) -> Result<Box<dyn Running>, LaunchFailure> {
        if self.setup.get().is_some() {
            return Err(not_started(
                "an agent in a container runs on pipes alone".to_owned(),
            ));
        }
        self.host.launch(command, limits)
    }

    fn launch_terminal(&self, command: &TurnCommand) -> Result<Box<dyn Running>, LaunchFailure> {
        if self.setup.get().is_some() {
            return Err(not_started(
                "an agent in a container runs on pipes alone".to_owned(),
            ));
        }
        self.host.launch_terminal(command)
    }

    /// The program of an agent in a box is found in the box, on the image's own path; the host's look for it says nothing of that.
    fn find_program(&self, command: &TurnCommand) -> Result<String, ProgramNotFound> {
        match self.setup.get() {
            Some(start) => Ok(start.program(command)),
            None => self.host.find_program(command),
        }
    }

    fn launch_piped(&self, command: &TurnCommand) -> Result<PipedProcess, LaunchFailure> {
        let Some(start) = self.setup.get() else {
            return self.host.launch_piped(command);
        };
        // A panic of the start is a start that failed, not a request that is left without a word.
        let Started {
            agent,
            runtime,
            after,
            launched,
        } = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| start.start(command)))
            .unwrap_or_else(|panic| {
                Err(format!(
                    "the start of the box panicked: {}",
                    panic
                        .downcast_ref::<String>()
                        .map(String::as_str)
                        .or_else(|| panic.downcast_ref::<&str>().copied())
                        .unwrap_or("no word of why")
                ))
            })
            .map_err(not_started)?;
        let (running, pipes) = match runtime.start_agent(&agent) {
            Ok(started) => started,
            Err(e) => {
                launched();
                after();
                return Err(not_started(e.to_string()));
            }
        };
        start.box_started();
        if launched() {
            // Broken off while the box was being started: it does not run on.
            let _ = runtime.kill(running.name());
            after();
            return Err(not_started(
                "the request was broken off before its box was started".to_owned(),
            ));
        }
        Ok(PipedProcess {
            stdin: pipes.stdin,
            stdout: pipes.stdout,
            stderr: pipes.stderr,
            process: Arc::new(BoxProcess {
                running,
                runtime,
                after: Mutex::new(Some(after)),
            }),
        })
    }
}

/// The agent's box as a process that the body ends: the end is the box's, by its name, and what is waited for is the box.
struct BoxProcess {
    running: Arc<dyn RunningBox>,
    runtime: Arc<dyn ContainerRuntime>,
    after: Mutex<Option<Box<dyn FnOnce() + Send>>>,
}

impl BoxProcess {
    /// The box has ended: what was made for it goes, once.
    fn ended(&self) {
        let after = self
            .after
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(after) = after {
            after();
        }
    }
}

fn io(e: impl std::fmt::Display) -> ProcessError {
    ProcessError::Io {
        error: e.to_string(),
    }
}

fn waited(code: Option<i32>) -> Waited {
    Waited {
        exit: Exit { code, signal: None },
        detail: String::new(),
    }
}

impl ProcessControl for BoxProcess {
    fn pid(&self) -> u32 {
        self.running.pid()
    }

    fn try_wait(&self) -> Result<Option<Waited>, ProcessError> {
        let over = self.running.try_wait().map_err(io)?;
        if over.is_some() {
            self.ended();
        }
        Ok(over.map(waited))
    }

    fn wait(&self) -> Result<Waited, ProcessError> {
        let over = self.running.wait();
        self.ended();
        over.map(waited).map_err(io)
    }

    /// A box has no gentler end than its own: its program is told nothing before it goes.
    fn terminate(&self, _: Duration) -> Result<(), ProcessError> {
        self.kill()
    }

    fn kill(&self) -> Result<(), ProcessError> {
        // A box that has ended is no failure to end.
        if self.running.try_wait().map_err(io)?.is_some() {
            return Ok(());
        }
        match self.runtime.kill(self.running.name()) {
            Ok(()) => Ok(()),
            Err(e) => match self.running.try_wait() {
                Ok(Some(_)) => Ok(()),
                _ => Err(io(e)),
            },
        }
    }
}

#[cfg(test)]
#[path = "launcher.test.rs"]
mod tests;
