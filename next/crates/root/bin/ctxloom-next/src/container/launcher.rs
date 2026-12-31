//! The launcher of an agent that works in a box: what the runner's body launches through, in place of the host's. Whatever is not the
//! agent itself (a turn's command, a terminal, the look for a program) is the host's launcher's; the agent's own command is put into the
//! box that the run's setup describes, and what the body holds of it is the box: its pipes, the process of the runtime's client that is
//! attached to it, and its end by its name.
//!
//! The setup is made by whoever reads the start (the reader of the launch), and shared with this as what a role brings is: a launch that
//! finds none is a launch on the host.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use container_ports::{AgentBox, ClosedNetwork, ContainerRuntime, Mount, RunningBox};
use engine_ports::{
    Exit, LaunchFailure, Limits, PipedProcess, ProcessControl, ProcessError, ProgramNotFound,
    RunnerLauncher, Running, TurnCommand, Waited,
};

/// What a box is made of, besides the command that is run in it.
pub(crate) struct BoxSetup {
    pub runtime: Arc<dyn ContainerRuntime>,
    /// The image's id.
    pub image: String,
    pub network: ClosedNetwork,
    /// The box's name, which ends it from any thread and from any later command.
    pub name: String,
    /// Every one of ctxloom's labels, the owner's among them.
    pub labels: Vec<(String, String)>,
    pub mounts: Vec<Mount>,
    /// What ctxloom itself puts into the box's environment, value and all.
    pub given: Vec<(String, String)>,
    /// The names of the variables that the command's own environment lends the box (the login, what the role and the companions name):
    /// no other name of it reaches the box.
    pub lent: Vec<String>,
}

/// The cell that the reader of the launch fills and the launcher looks in.
pub(crate) type SharedSetup = Arc<OnceLock<BoxSetup>>;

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
            Some(_) => Ok(command.program.clone()),
            None => self.host.find_program(command),
        }
    }

    fn launch_piped(&self, command: &TurnCommand) -> Result<PipedProcess, LaunchFailure> {
        let Some(setup) = self.setup.get() else {
            return self.host.launch_piped(command);
        };
        let Some(work_dir) = command.cwd.as_deref().map(std::path::PathBuf::from) else {
            return Err(not_started(
                "an agent in a container has a directory to work in, and the command has none"
                    .to_owned(),
            ));
        };
        let mut env = setup.given.clone();
        for name in &setup.lent {
            if let Some(value) = command.env.get(name) {
                if !env.iter().any(|(given, _)| given == name) {
                    env.push((name.clone(), value.clone()));
                }
            }
        }
        let mut words = vec![command.program.clone()];
        words.extend(command.args.iter().cloned());
        let agent = AgentBox {
            name: setup.name.clone(),
            image: setup.image.clone(),
            network: setup.network.clone(),
            labels: setup.labels.clone(),
            mounts: setup.mounts.clone(),
            env,
            work_dir,
            command: words,
        };
        let (running, pipes) = setup
            .runtime
            .start_agent(&agent)
            .map_err(|e| not_started(e.to_string()))?;
        Ok(PipedProcess {
            stdin: pipes.stdin,
            stdout: pipes.stdout,
            stderr: pipes.stderr,
            process: Arc::new(BoxProcess {
                running,
                runtime: Arc::clone(&setup.runtime),
            }),
        })
    }
}

/// The agent's box as a process that the body ends: the end is the box's, by its name, and what is waited for is the box.
struct BoxProcess {
    running: Arc<dyn RunningBox>,
    runtime: Arc<dyn ContainerRuntime>,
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
        Ok(self.running.try_wait().map_err(io)?.map(waited))
    }

    fn wait(&self) -> Result<Waited, ProcessError> {
        self.running.wait().map(waited).map_err(io)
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
