//! A program run on a pseudo-terminal, as Alice runs `ctxloom run` in a window: what she sees is what it prints, what she types
//! is written to it, and closing her window hangs it up. The terminal's own wait is a bell rung when output comes.

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd as _, FromRawFd, OwnedFd};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::stand_in::{ring, Bell};

struct Screen {
    text: Mutex<String>,
    closed: AtomicBool,
}

/// One terminal with a program on it.
pub struct Terminal {
    master: Option<File>,
    /// Tells the reader of the screen to let go of its end of the terminal, when her window is closed.
    wake: Option<File>,
    pub child: Child,
    /// The command line it was started with, as it is quoted when it fails.
    pub line: String,
    screen: Arc<Screen>,
    bells: std::path::PathBuf,
}

impl Terminal {
    /// Runs `program args` in `cwd` with exactly `env`, on a new terminal. `bells` is a folder that holds this terminal's bells.
    pub fn spawn(
        program: &Path,
        args: &[String],
        env: &[(String, String)],
        cwd: &Path,
        bells: &Path,
    ) -> std::io::Result<Terminal> {
        let (mut master_fd, mut slave_fd) = (0, 0);
        // SAFETY: both descriptors are out-parameters of `openpty`, which fills them on success.
        let opened = unsafe {
            libc::openpty(
                &mut master_fd,
                &mut slave_fd,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        if opened != 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: `openpty` made these descriptors and nothing else owns them.
        let (master, slave) = unsafe {
            (
                OwnedFd::from_raw_fd(master_fd),
                OwnedFd::from_raw_fd(slave_fd),
            )
        };
        // The master is Alice's window: the program and what it starts must not hold it, or closing the window hangs nothing up.
        // SAFETY: a flag set on a descriptor that is ours.
        unsafe { libc::fcntl(master.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) };
        let mut command = Command::new(program);
        command
            .args(args)
            .env_clear()
            .envs(env.iter().cloned())
            .current_dir(cwd);
        command.stdin(Stdio::from(slave.try_clone()?));
        command.stdout(Stdio::from(slave.try_clone()?));
        command.stderr(Stdio::from(slave));
        // SAFETY: only async-signal-safe calls between fork and exec: a new session, with the terminal as its own.
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                libc::ioctl(0, libc::TIOCSCTTY, 0);
                Ok(())
            });
        }
        let child = command.spawn()?;
        let master = File::from(master);
        let screen = Arc::new(Screen {
            text: Mutex::new(String::new()),
            closed: AtomicBool::new(false),
        });
        let (mut reader, shown, bells_dir) =
            (master.try_clone()?, Arc::clone(&screen), bells.to_owned());
        let mut ends = [0; 2];
        // SAFETY: `pipe` fills the two descriptors on success.
        if unsafe { libc::pipe(ends.as_mut_ptr()) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: `pipe` made these descriptors and nothing else owns them.
        let (wake_read, wake) = unsafe { (File::from_raw_fd(ends[0]), File::from_raw_fd(ends[1])) };
        std::thread::spawn(move || {
            use std::os::fd::AsRawFd;
            let mut buffer = [0u8; 4096];
            loop {
                // Waits for what the program shows, or for the window to be closed: whichever comes.
                let mut watched = [
                    libc::pollfd {
                        fd: reader.as_raw_fd(),
                        events: libc::POLLIN,
                        revents: 0,
                    },
                    libc::pollfd {
                        fd: wake_read.as_raw_fd(),
                        events: libc::POLLIN,
                        revents: 0,
                    },
                ];
                // SAFETY: two valid pollfds, and a count of two.
                let ready = unsafe { libc::poll(watched.as_mut_ptr(), 2, -1) };
                if ready < 0
                    && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted
                {
                    break;
                }
                if watched[1].revents != 0 {
                    break;
                }
                if watched[0].revents == 0 {
                    continue;
                }
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        shown
                            .text
                            .lock()
                            .expect("not poisoned")
                            .push_str(&String::from_utf8_lossy(&buffer[..n]));
                        let _ = crate::stand_in::ring_all(&bells_dir);
                    }
                }
            }
            shown.closed.store(true, Ordering::SeqCst);
            let _ = crate::stand_in::ring_all(&bells_dir);
        });
        Ok(Terminal {
            master: Some(master),
            wake: Some(wake),
            child,
            line: String::new(),
            screen,
            bells: bells.to_owned(),
        })
    }

    /// Whether the command still runs, or has ended and what it printed has not all come yet.
    pub fn busy(&self) -> bool {
        super::is_running(self.child.id()) || (!self.closed() && self.screen().is_empty())
    }

    /// What the command was and showed, if it has ended; it is not reaped. What it printed arrives after it ends, so an end that has
    /// shown nothing yet and whose terminal is still open is not yet seen: the screen rings its bell with what it shows, and with
    /// its close.
    pub fn peek(&self) -> Option<super::Ran> {
        let (code, signal) = super::ended_as(self.child.id())?;
        if !self.closed() && self.screen().is_empty() {
            return None;
        }
        Some(super::Ran {
            line: self.line.clone(),
            code,
            signal,
            stdout: self.screen(),
            stderr: String::new(),
        })
    }

    /// What is on her screen so far, as text.
    pub fn screen(&self) -> String {
        self.screen.text.lock().expect("not poisoned").clone()
    }

    /// Whether the terminal has closed: the program and everything holding the terminal have ended.
    pub fn closed(&self) -> bool {
        self.screen.closed.load(Ordering::SeqCst)
    }

    /// Types `text` as keys, with no Enter: a program that reads a burst of keys as one paste (a real agent's) takes the Enter of a line
    /// typed at once for a new line of it, so the Enter is a key of its own, a moment later.
    pub fn type_text(&mut self, text: &str) -> std::io::Result<()> {
        let master = self
            .master
            .as_mut()
            .ok_or_else(|| std::io::Error::other("the terminal is closed"))?;
        master.write_all(text.as_bytes())
    }

    /// Types a line, as keys, Enter included.
    pub fn type_line(&mut self, line: &str) -> std::io::Result<()> {
        let master = self
            .master
            .as_mut()
            .ok_or_else(|| std::io::Error::other("the terminal is closed"))?;
        master.write_all(format!("{line}\r").as_bytes())
    }

    /// Closes her window: the terminal's master goes, and the program's session is hung up.
    pub fn hang_up(&mut self) {
        self.master = None;
        // The reader of the screen holds the terminal's other end: it lets go, and the program's session is hung up.
        if let Some(mut wake) = self.wake.take() {
            let _ = wake.write_all(b"x");
        }
    }

    /// Blocks until `ready` holds of the screen, the terminal has closed, or `deadline` seconds have passed on a backstop.
    pub fn wait(
        &self,
        deadline: std::time::Duration,
        ready: impl Fn(&str) -> bool,
    ) -> Result<String, String> {
        let bell = Bell::create(&self.bells).map_err(|e| e.to_string())?;
        let over = Arc::new(AtomicBool::new(false));
        let (flag, path) = (Arc::clone(&over), bell.path().to_owned());
        std::thread::spawn(move || {
            std::thread::sleep(deadline);
            flag.store(true, Ordering::SeqCst);
            let _ = ring(&path);
        });
        loop {
            let seen = self.screen();
            if ready(&seen) {
                over.store(true, Ordering::SeqCst);
                return Ok(seen);
            }
            if self.closed() {
                return Err(format!("the terminal closed first; it showed: {seen:?}"));
            }
            if over.load(Ordering::SeqCst) {
                return Err(format!("not shown in time; the terminal showed: {seen:?}"));
            }
            bell.wait().map_err(|e| e.to_string())?;
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.master = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
