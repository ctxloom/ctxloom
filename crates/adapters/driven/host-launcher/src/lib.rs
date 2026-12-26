//! The [`RunnerLauncher`] port on the host (step 1b-i): one turn's command run
//! to its end through rust-support's `run-within`. The command runs under a
//! deadline, its whole process tree is killed when the deadline passes, its
//! output is bounded per stream and the wait for that output is bounded too
//! (`drain_grace`). Its environment is exactly the command's: nothing of this
//! process's leaks in.
//!
//! Each launch runs `run-within` on a thread of its own, so that the caller
//! hears the pid at the real spawn (`run_within_started`) while the command is
//! still running: [`RunnerLauncher::launch`] returns once the spawn has
//! happened (or failed), and [`Running::finish`] joins the thread. A caller
//! that drops the [`Running`] without finishing it leaves the command to its
//! deadline (a turn) or to the human (a terminal session).
//!
//! A [`engine_ports::Launch`] (T10, the one launch `run_launcher::launch_of`
//! makes) is started as its kind is, through the port's
//! [`RunnerLauncher::start`]: a one-shot's turn as a turn, a terminal's (and
//! an editor's) as the terminal session below, each exactly as the launch
//! says (its program as found, its whole environment); a child is started by
//! [`RunnerLauncher::start_child`] on the pipes of
//! [`RunnerLauncher::launch_piped`] (a process tree of its own, no deadline,
//! ended through its handle) and is refused by `start`.
//!
//! The human's terminal session is `run_within::run_terminal`: the command
//! has this process's stdin, stdout and stderr, stays in this process's
//! process group (so a Ctrl-C at the terminal reaches it as it reaches any
//! program she started), and has no deadline. A [`Stop`] given at
//! [`HostLauncher::stopped_by`] ends it: only the DIRECT child, not its
//! descendants, is asked to stop (SIGTERM to that one process; none on
//! Windows), given `run-within`'s `Terminal::STOP_GRACE` (five seconds), then
//! killed. Unix is what is tested; macOS and Windows are not.
//!
//! The same [`Stop`] ends a turn (ruling 114): its whole process tree is
//! asked to stop (SIGTERM to its group), given `run-within`'s stop grace
//! (five seconds) to exit, then killed, so a caller that heard a signal asking
//! it to stop leaves no engine behind.
//!
//! Limits (`run-within`'s): a descendant of a turn that calls `setsid` or
//! `setpgid` escapes the kill, and a turn runs in a process group of its own,
//! so a Ctrl-C at the terminal does not reach it: the caller hears it and
//! requests the [`Stop`].

use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::mpsc;
use std::sync::Arc;
use std::thread::JoinHandle;

use engine_ports::{
    Exit, LaunchFailure, Limits, PipedProcess, ProcessControl, ProcessError, ProgramNotFound,
    RunnerLauncher, Running, TurnCommand, TurnOutput, Waited,
};
use file_system::Fs;
pub use run_within::Stop;
use run_within::{run_piped, run_terminal, run_within_stopped_by, Piped, RunError, Spec, Within};

mod find;

/// Launches a command on this host.
#[derive(Clone, Debug, Default)]
pub struct HostLauncher {
    stop: Stop,
    /// The filesystem a command's program is looked for on; none, the
    /// program is spawned as named ([`RunnerLauncher::find_program`]).
    fs: Option<Arc<dyn Fs>>,
    /// Where each command is placed before it is run; none, commands run as
    /// they are.
    place: Option<Placing>,
}

/// A [`Place`], shown as what it is.
#[derive(Clone)]
struct Placing(Place);

impl std::fmt::Debug for Placing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Placing")
    }
}

/// How a command is placed before it is run: the program and arguments it
/// is to be run as, given the program, its arguments and its WHOLE
/// environment (which it may add to). A caller that puts commands in a
/// cgroup of their own (`scope-systemd`) supplies it; this crate knows
/// nothing of how.
pub type Place = Arc<
    dyn Fn(&str, &[String], &mut BTreeMap<String, String>) -> (String, Vec<String>) + Send + Sync,
>;

impl HostLauncher {
    /// A launcher whose turns and terminal sessions end when `stop` is
    /// requested: a turn's tree asked to stop, then killed after the grace; a
    /// terminal session's direct child asked to stop, then killed after the
    /// grace.
    pub fn stopped_by(stop: Stop) -> HostLauncher {
        HostLauncher {
            stop,
            fs: None,
            place: None,
        }
    }

    /// The same, finding each command's program on its own `PATH` through
    /// `fs`, by the rules of `fs`'s OS (PATHEXT on Windows, which std's spawn
    /// does not try), before it is spawned.
    pub fn searching(mut self, fs: Arc<dyn Fs>) -> HostLauncher {
        self.fs = Some(fs);
        self
    }

    /// The same, each command placed by `place` before it is run (a
    /// memory-capped cgroup of its own, say).
    pub fn placed(mut self, place: Place) -> HostLauncher {
        self.place = Some(Placing(place));
        self
    }

    /// Whether the program of `command`, when it is named by a path, is
    /// there: a placement would turn the spawn's NotFound into the placer's
    /// own exit status, so a program that is not there is run as it is and
    /// fails as it always did. A bare name is found beforehand
    /// ([`RunnerLauncher::find_program`]).
    fn is_there(&self, command: &TurnCommand) -> bool {
        let named_by_path = command.program.contains(['/', '\\']);
        match (&self.fs, named_by_path) {
            (Some(fs), true) => fs
                .exists(std::path::Path::new(&command.program))
                .unwrap_or(true),
            _ => true,
        }
    }

    /// `command` as a run spec, placed when this launcher places.
    fn spec(&self, command: &TurnCommand) -> Spec {
        let Some(Placing(place)) = self.place.as_ref().filter(|_| self.is_there(command)) else {
            return spec_of(command, &command.program, &command.args, &command.env);
        };
        let mut env = command.env.clone();
        let (program, args) = place(&command.program, &command.args, &mut env);
        spec_of(command, &program, &args, &env)
    }
}

/// A command running on a thread of its own.
struct Host {
    pid: u32,
    thread: JoinHandle<Result<TurnOutput, LaunchFailure>>,
}

impl Running for Host {
    fn pid(&self) -> u32 {
        self.pid
    }

    fn finish(self: Box<Self>) -> Result<TurnOutput, LaunchFailure> {
        self.thread.join().unwrap_or_else(|_| {
            Err(LaunchFailure {
                deterministic: false,
                detail: "the thread running the command panicked".to_string(),
            })
        })
    }
}

/// Run `work` on a thread of its own and return once it has said the pid (the
/// spawn happened) or failed to spawn.
fn spawn_on_thread(
    work: impl FnOnce(&dyn Fn(u32)) -> Result<TurnOutput, RunError> + Send + 'static,
) -> Result<Box<dyn Running>, LaunchFailure> {
    let (tell, hear) = mpsc::channel::<Result<u32, LaunchFailure>>();
    let thread = std::thread::spawn(move || {
        let started = Cell::new(false);
        let result = work(&|pid| {
            started.set(true);
            let _ = tell.send(Ok(pid));
        })
        .map_err(|error| failure(&error));
        if let (false, Err(failure)) = (started.get(), &result) {
            let _ = tell.send(Err(failure.clone()));
        }
        result
    });
    match hear.recv() {
        Ok(Ok(pid)) => Ok(Box::new(Host { pid, thread })),
        Ok(Err(failure)) => {
            let _ = thread.join();
            Err(failure)
        }
        Err(_) => Err(LaunchFailure {
            deterministic: false,
            detail: "the thread running the command ended before it spawned".to_string(),
        }),
    }
}

fn failure(error: &RunError) -> LaunchFailure {
    LaunchFailure {
        // A program that is not there is not there next time either.
        deterministic: error.io().kind() == std::io::ErrorKind::NotFound,
        detail: error.io().to_string(),
    }
}

fn spec_of(
    command: &TurnCommand,
    program: &str,
    args: &[String],
    env: &BTreeMap<String, String>,
) -> Spec {
    let mut spec = Spec::new(program).args(args).envs(env);
    if !command.stdin.is_empty() {
        spec = spec.stdin(command.stdin.clone());
    }
    if let Some(cwd) = &command.cwd {
        spec = spec.current_dir(cwd);
    }
    spec
}

fn exit_of(status: std::process::ExitStatus) -> Exit {
    Exit {
        code: status.code(),
        signal: os::process::exit_signal(status),
    }
}

/// A process on this host, as a handle: its tree is waited on and ended.
struct HostProcess(Piped);

fn process_error(error: &RunError) -> ProcessError {
    ProcessError::Io {
        error: error.to_string(),
    }
}

fn waited_of(status: std::process::ExitStatus) -> Waited {
    Waited {
        exit: exit_of(status),
        detail: String::new(),
    }
}

impl ProcessControl for HostProcess {
    fn pid(&self) -> u32 {
        self.0.id()
    }

    fn try_wait(&self) -> Result<Option<Waited>, ProcessError> {
        self.0
            .try_wait()
            .map(|status| status.map(waited_of))
            .map_err(|error| process_error(&error))
    }

    fn wait(&self) -> Result<Waited, ProcessError> {
        self.0
            .wait()
            .map(waited_of)
            .map_err(|error| process_error(&error))
    }

    fn terminate(&self, grace: std::time::Duration) -> Result<(), ProcessError> {
        self.0
            .terminate_tree(grace)
            .map_err(|error| process_error(&error))
    }

    fn kill(&self) -> Result<(), ProcessError> {
        self.0.kill_tree().map_err(|error| process_error(&error))
    }
}

impl RunnerLauncher for HostLauncher {
    fn launch(
        &self,
        command: &TurnCommand,
        limits: &Limits,
    ) -> Result<Box<dyn Running>, LaunchFailure> {
        let spec = self.spec(command);
        let within = Within::new(limits.deadline)
            .drain_grace(limits.drain_grace)
            .max_bytes(limits.max_bytes);
        let stop = self.stop.clone();
        spawn_on_thread(move |started| {
            run_within_stopped_by(&spec, &within, &stop, started).map(|outcome| TurnOutput {
                exit: outcome.status.map_or(
                    Exit {
                        code: None,
                        signal: None,
                    },
                    exit_of,
                ),
                stdout: outcome.stdout,
                stderr: outcome.stderr,
                timed_out: outcome.timed_out,
                truncated: outcome.truncated,
                drain_incomplete: outcome.drain_incomplete,
            })
        })
    }

    fn launch_piped(&self, command: &TurnCommand) -> Result<PipedProcess, LaunchFailure> {
        let (piped, pipes) =
            run_piped(&self.spec(command), |_| {}).map_err(|error| failure(&error))?;
        Ok(PipedProcess {
            stdin: Box::new(pipes.stdin),
            stdout: Box::new(pipes.stdout),
            stderr: Box::new(pipes.stderr),
            process: Arc::new(HostProcess(piped)),
        })
    }

    fn find_program(&self, command: &TurnCommand) -> Result<String, ProgramNotFound> {
        match &self.fs {
            Some(fs) => find::find(fs.as_ref(), fs.os().flavor(), command),
            None => Ok(command.program.clone()),
        }
    }

    fn launch_terminal(&self, command: &TurnCommand) -> Result<Box<dyn Running>, LaunchFailure> {
        let spec = self.spec(command);
        let stop = self.stop.clone();
        spawn_on_thread(move |started| {
            run_terminal(&spec, &stop, started).map(|outcome| TurnOutput {
                exit: exit_of(outcome.status),
                stdout: Vec::new(),
                stderr: Vec::new(),
                timed_out: false,
                truncated: false,
                drain_incomplete: false,
            })
        })
    }
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
