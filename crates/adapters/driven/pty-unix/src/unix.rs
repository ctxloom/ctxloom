//! The pty itself (the `pty-process` feature).

use std::io::{self, Read, Write};
use std::process::Child;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pty_ports::{Chunk, Exit, Output, PseudoTerminal, Size, Spawn};

/// How often a wait looks whether the program ended.
const POLL: Duration = Duration::from_millis(10);

pub(crate) fn spawn(spawn: &Spawn) -> io::Result<Box<dyn PseudoTerminal>> {
    let (pty, pts) = pty_process::blocking::open().map_err(io::Error::other)?;
    pty.resize(size(spawn.size)).map_err(io::Error::other)?;
    let mut command = pty_process::blocking::Command::new(&spawn.program)
        .args(&spawn.args)
        .env_clear()
        .envs(spawn.env.iter().map(|(name, value)| (name, value)));
    if let Some(dir) = &spawn.cwd {
        command = command.current_dir(dir);
    }
    let started = Instant::now();
    let child = command.spawn(pts).map_err(|e| match e {
        pty_process::Error::Io(e) => e,
        other => io::Error::other(other),
    })?;
    let pty = Arc::new(pty);
    Ok(Box::new(Terminal {
        output: Some(Box::new(Reader {
            pty: Arc::clone(&pty),
            started,
            closed: false,
        })),
        pty,
        child,
        exited: None,
    }))
}

fn size(size: Size) -> pty_process::Size {
    pty_process::Size::new(size.rows, size.columns)
}

struct Terminal {
    pty: Arc<pty_process::blocking::Pty>,
    output: Option<Box<dyn Output>>,
    child: Child,
    exited: Option<Exit>,
}

impl PseudoTerminal for Terminal {
    fn output(&mut self) -> Option<Box<dyn Output>> {
        self.output.take()
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut pty = &*self.pty;
        pty.write_all(bytes)?;
        pty.flush()
    }

    fn resize(&mut self, to: Size) -> io::Result<()> {
        self.pty.resize(size(to)).map_err(io::Error::other)
    }

    fn wait(&mut self, within: Duration) -> io::Result<Option<Exit>> {
        let deadline = Instant::now() + within;
        loop {
            if let Some(exit) = self.exited {
                return Ok(Some(exit));
            }
            if let Some(status) = self.child.try_wait()? {
                self.exited = Some(Exit {
                    code: status.code(),
                });
                continue;
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(None);
            }
            std::thread::sleep(POLL.min(deadline - now));
        }
    }

    fn kill(&mut self) -> io::Result<()> {
        if self.exited.is_some() {
            return Ok(());
        }
        self.child.kill()
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.kill();
        let _ = self.child.wait();
    }
}

struct Reader {
    pty: Arc<pty_process::blocking::Pty>,
    started: Instant,
    closed: bool,
}

/// EIO: what a pty's master side reads once no one holds the terminal.
const EIO: i32 = 5;

impl Output for Reader {
    fn next_chunk(&mut self) -> io::Result<Option<Chunk>> {
        let mut buffer = [0_u8; 8192];
        while !self.closed {
            let mut pty = &*self.pty;
            match pty.read(&mut buffer) {
                Ok(0) => self.closed = true,
                Ok(n) => {
                    return Ok(Some(Chunk {
                        at: self.started.elapsed(),
                        bytes: buffer[..n].to_vec(),
                    }))
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) if e.raw_os_error() == Some(EIO) => self.closed = true,
                Err(e) => return Err(e),
            }
        }
        Ok(None)
    }
}
