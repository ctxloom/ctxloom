//! A process whose other end a test plays: the pipes are in-memory, the
//! peer says what the engine would write and hears what the caller writes,
//! and the process ends when the peer says so. Nothing spawns and nothing
//! sleeps: every wait is on what the peer or the caller does next.

use std::io::{self, Read, Write};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::{
    Exit, LaunchFailure, Limits, PipedProcess, ProcessControl, ProcessError, RunnerLauncher,
    Running, TurnCommand, Waited,
};

/// A scripted process's pid.
pub const SCRIPTED_PID: u32 = 4242;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The read end of a channel as a `Read`: end of input when the sender is
/// dropped.
struct Pipe {
    from: Receiver<Vec<u8>>,
    pending: Vec<u8>,
}

impl Read for Pipe {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.pending.is_empty() {
            match self.from.recv() {
                Ok(bytes) => self.pending = bytes,
                Err(_) => return Ok(0),
            }
        }
        let n = into.len().min(self.pending.len());
        into[..n].copy_from_slice(&self.pending[..n]);
        self.pending.drain(..n);
        Ok(n)
    }
}

/// The write end of a channel as a `Write`: dropping it is the reader's end
/// of input.
struct Sink(Sender<Vec<u8>>);

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0
            .send(bytes.to_vec())
            .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[derive(Default)]
struct Ending {
    waited: Mutex<Option<Waited>>,
    over: Condvar,
}

impl Ending {
    /// Over, with `exit`; the first ending stands.
    fn end(&self, exit: Exit) {
        let mut waited = locked(&self.waited);
        if waited.is_none() {
            *waited = Some(Waited {
                exit,
                detail: String::new(),
            });
        }
        self.over.notify_all();
    }
}

struct Handle(Arc<Ending>);

impl ProcessControl for Handle {
    fn pid(&self) -> u32 {
        SCRIPTED_PID
    }

    fn try_wait(&self) -> Result<Option<Waited>, ProcessError> {
        Ok(locked(&self.0.waited).clone())
    }

    fn wait(&self) -> Result<Waited, ProcessError> {
        let mut waited = locked(&self.0.waited);
        loop {
            if let Some(over) = waited.clone() {
                return Ok(over);
            }
            waited = self
                .0
                .over
                .wait(waited)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn terminate(&self, _: Duration) -> Result<(), ProcessError> {
        self.0.end(Exit {
            code: None,
            signal: Some(15),
        });
        Ok(())
    }

    fn kill(&self) -> Result<(), ProcessError> {
        self.0.end(Exit {
            code: None,
            signal: Some(9),
        });
        Ok(())
    }
}

/// The scripted process's far end.
pub struct Peer {
    to_engine: Option<Sender<Vec<u8>>>,
    stderr: Option<Sender<Vec<u8>>>,
    heard: Pipe,
    ending: Arc<Ending>,
}

impl Peer {
    /// Write `line` and a newline on the engine's stdout.
    pub fn say(&self, line: &str) {
        if let Some(to) = &self.to_engine {
            let _ = to.send(format!("{line}\n").into_bytes());
        }
    }

    /// Write `text` on the engine's stderr.
    pub fn say_stderr(&self, text: &str) {
        if let Some(to) = &self.stderr {
            let _ = to.send(text.as_bytes().to_vec());
        }
    }

    /// The next line the caller wrote to the process's stdin; `None` once
    /// the caller has closed it and every line was heard.
    pub fn heard(&mut self) -> Option<String> {
        let mut line = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            match self.heard.read(&mut byte) {
                Ok(1) if byte[0] == b'\n' => break,
                Ok(1) => line.push(byte[0]),
                _ if line.is_empty() => return None,
                _ => break,
            }
        }
        Some(String::from_utf8_lossy(&line).into_owned())
    }

    /// The process ends with `exit`: its outputs end and its wait answers.
    pub fn exit(mut self, exit: Exit) {
        self.to_engine = None;
        self.stderr = None;
        self.ending.end(exit);
    }
}

/// A process the test plays the far end of.
pub fn scripted_process() -> (PipedProcess, Peer) {
    let (stdin, heard) = mpsc::channel();
    let (to_engine, stdout) = mpsc::channel();
    let (stderr_to, stderr) = mpsc::channel();
    let ending = Arc::new(Ending::default());
    let process = PipedProcess {
        stdin: Box::new(Sink(stdin)),
        stdout: Box::new(Pipe {
            from: stdout,
            pending: Vec::new(),
        }),
        stderr: Box::new(Pipe {
            from: stderr,
            pending: Vec::new(),
        }),
        process: Arc::new(Handle(Arc::clone(&ending))),
    };
    let peer = Peer {
        to_engine: Some(to_engine),
        stderr: Some(stderr_to),
        heard: Pipe {
            from: heard,
            pending: Vec::new(),
        },
        ending,
    };
    (process, peer)
}

/// A launcher that hands over `process` once, whatever it is asked to start.
pub struct Handing(Mutex<Option<PipedProcess>>);

impl Handing {
    pub fn the(process: PipedProcess) -> Handing {
        Handing(Mutex::new(Some(process)))
    }
}

impl RunnerLauncher for Handing {
    fn launch(&self, _: &TurnCommand, _: &Limits) -> Result<Box<dyn Running>, LaunchFailure> {
        unreachable!("a turn is not handed a process")
    }

    fn launch_terminal(&self, _: &TurnCommand) -> Result<Box<dyn Running>, LaunchFailure> {
        unreachable!("a terminal is not handed a process")
    }

    fn launch_piped(&self, _: &TurnCommand) -> Result<PipedProcess, LaunchFailure> {
        locked(&self.0).take().ok_or_else(|| LaunchFailure {
            deterministic: true,
            detail: "the scripted process was handed over already".to_string(),
        })
    }
}

#[cfg(test)]
#[path = "scripted.test.rs"]
mod tests;
