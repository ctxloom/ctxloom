//! A launcher that really spawns a command, for engine tests that run a fake
//! program. Compiled only in tests; engine-opencode includes this same file.
//! The core may not spawn (clippy.toml), so the spawn lives in an adapter.

use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use run_ports::{
    Exit, LaunchFailure, Limits, PipedProcess, ProcessControl, ProcessError, RunnerLauncher,
    Running, TurnCommand, Waited,
};

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A launcher that spawns the command itself with `std` (its environment
/// exactly the command's), for tests that run a fake program. Ending it ends
/// the process, not its descendants.
pub struct Spawning;

struct Spawned(Mutex<std::process::Child>);

fn exit_of(status: std::process::ExitStatus) -> Exit {
    // std spells a signal death in the status's text ("signal: 9 (SIGKILL)"),
    // and the os crate has no accessor, so the text is read rather than
    // naming the platform here.
    let signal = status
        .to_string()
        .strip_prefix("signal: ")
        .and_then(|rest| rest.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|digits| digits.parse().ok());
    Exit {
        code: status.code(),
        signal,
    }
}

fn io_error(error: &io::Error) -> ProcessError {
    ProcessError::Io {
        error: error.to_string(),
    }
}

impl ProcessControl for Spawned {
    fn pid(&self) -> u32 {
        locked(&self.0).id()
    }

    fn try_wait(&self) -> Result<Option<Waited>, ProcessError> {
        let status = locked(&self.0).try_wait().map_err(|e| io_error(&e))?;
        Ok(status.map(|status| Waited {
            exit: exit_of(status),
            detail: String::new(),
        }))
    }

    fn wait(&self) -> Result<Waited, ProcessError> {
        loop {
            if let Some(waited) = self.try_wait()? {
                return Ok(waited);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn terminate(&self, _: Duration) -> Result<(), ProcessError> {
        self.kill()
    }

    fn kill(&self) -> Result<(), ProcessError> {
        let mut child = locked(&self.0);
        match child.kill() {
            Ok(()) => Ok(()),
            // Already over: nothing to kill.
            Err(error) if error.kind() == io::ErrorKind::InvalidInput => Ok(()),
            Err(error) => Err(io_error(&error)),
        }
    }
}

impl RunnerLauncher for Spawning {
    fn launch(&self, _: &TurnCommand, _: &Limits) -> Result<Box<dyn Running>, LaunchFailure> {
        unreachable!("a turn is not spawned here")
    }

    fn launch_terminal(&self, _: &TurnCommand) -> Result<Box<dyn Running>, LaunchFailure> {
        unreachable!("a terminal is not spawned here")
    }

    fn launch_piped(&self, command: &TurnCommand) -> Result<PipedProcess, LaunchFailure> {
        let mut spawn = std::process::Command::new(&command.program);
        spawn
            .args(&command.args)
            .env_clear()
            .envs(&command.env)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        if let Some(cwd) = &command.cwd {
            spawn.current_dir(cwd);
        }
        let mut child = spawn.spawn().map_err(|error| LaunchFailure {
            deterministic: error.kind() == io::ErrorKind::NotFound,
            detail: error.to_string(),
        })?;
        let (Some(stdin), Some(stdout), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            unreachable!("three pipes were asked for")
        };
        Ok(PipedProcess {
            stdin: Box::new(stdin),
            stdout: Box::new(stdout),
            stderr: Box::new(stderr),
            process: Arc::new(Spawned(Mutex::new(child))),
        })
    }
}
