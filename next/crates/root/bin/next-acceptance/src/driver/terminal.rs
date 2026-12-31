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
    /// Whether the reader has read all that the terminal holds and waits for more. What starts the program's own descendants may hold
    /// the terminal open long after the program is gone, so the close is not the only sign that the screen is complete.
    idle: AtomicBool,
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
            idle: AtomicBool::new(false),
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
        std::thread::spawn(move || read_screen(&mut reader, &wake_read, &shown, &bells_dir));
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
        super::is_running(self.child.id()) || !self.complete()
    }

    /// Whether what the command printed has all come to the screen: the terminal has closed, or nothing is unread on the master, the
    /// reader is idle and there is text. Asked in this order: once the program is gone all it wrote lies in the terminal, so nothing
    /// unread means the reader has taken it, and it is idle again only after it has pushed it. A program's descendants that hold the
    /// terminal open do not keep the screen from being complete.
    fn complete(&self) -> bool {
        self.closed()
            || (!self.unread()
                && self.screen.idle.load(Ordering::SeqCst)
                && !self.screen().is_empty())
    }

    /// Whether the master holds what the reader has not yet read.
    fn unread(&self) -> bool {
        let Some(master) = self.master.as_ref() else {
            return false;
        };
        let mut watched = libc::pollfd {
            fd: master.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid pollfd, and a count of one; a timeout of nothing returns at once.
        unsafe { libc::poll(&mut watched, 1, 0) > 0 && watched.revents & libc::POLLIN != 0 }
    }

    /// What the command was and showed, if it has ended; it is not reaped. What it printed arrives after it ends: the end is seen only
    /// when the screen is complete. The screen rings its bell with what it shows, when the reader has read to the end, and with its close.
    pub fn peek(&self) -> Option<super::Ran> {
        let (code, signal) = super::ended_as(self.child.id())?;
        if !self.complete() {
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

    /// Waits until the command has ended and what it printed has come to the screen, or `within` is over: what it was and showed, as
    /// [`Terminal::peek`] gives it, and not before.
    pub fn ended(&self, within: std::time::Duration) -> Option<super::Ran> {
        let began = std::time::Instant::now();
        if !gone(self.child.id(), within) {
            return None;
        }
        // What it printed arrives after it ends: the screen rings its bell with what it shows and with its close.
        let left = within.saturating_sub(began.elapsed());
        // Whether the wait ends in a result or in the close of the terminal does not matter: the screen is as complete as it will be.
        let _ = self.wait(left, |_| self.peek().is_some());
        self.peek()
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

/// The reader of the screen: what the program shows is read to `shown`, and the end is told when the terminal closes or the window is
/// closed (`wake_read` has a byte).
fn read_screen(reader: &mut File, wake_read: &File, shown: &Screen, bells_dir: &Path) {
    use std::os::fd::AsRawFd;
    let mut buffer = [0u8; 4096];
    loop {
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
        // What is there is read first; when nothing is, the screen is complete as far as the terminal holds, and the wait for what
        // the program shows, or for the window to be closed, begins.
        // SAFETY: two valid pollfds, and a count of two.
        let mut ready = unsafe { libc::poll(watched.as_mut_ptr(), 2, 0) };
        if ready == 0 {
            shown.idle.store(true, Ordering::SeqCst);
            let _ = crate::stand_in::ring_all(bells_dir);
            // SAFETY: as above.
            ready = unsafe { libc::poll(watched.as_mut_ptr(), 2, -1) };
            shown.idle.store(false, Ordering::SeqCst);
        }
        if ready < 0 && std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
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
                let _ = crate::stand_in::ring_all(bells_dir);
            }
        }
    }
    shown.closed.store(true, Ordering::SeqCst);
    let _ = crate::stand_in::ring_all(bells_dir);
}

/// Blocks until process `pid` is gone, by its process file descriptor: no polling. `false` when it is still there after `within`.
fn gone(pid: u32, within: std::time::Duration) -> bool {
    // SAFETY: `pidfd_open` takes a number and flags and returns a descriptor or -1; nothing is shared.
    let fd = unsafe {
        libc::syscall(
            libc::SYS_pidfd_open,
            libc::pid_t::try_from(pid).unwrap_or(0),
            0,
        )
    };
    if fd < 0 {
        return super::ended_as(pid).is_some();
    }
    let mut poll = libc::pollfd {
        fd: i32::try_from(fd).unwrap_or(-1),
        events: libc::POLLIN,
        revents: 0,
    };
    let millis = i32::try_from(within.as_millis()).unwrap_or(i32::MAX);
    // SAFETY: one valid `pollfd`, which lives through the call; the descriptor is closed after.
    let ready = unsafe { libc::poll(&mut poll, 1, millis) };
    // SAFETY: the descriptor was opened above and is not used again.
    unsafe { libc::close(poll.fd) };
    ready > 0
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.master = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The end of a command is seen before its text: the command is gone while what it printed has not come to the screen. The text is
    /// let in only once the wait for the end is waiting (its bell is there), so that the order holds on every run.
    #[test]
    fn the_end_of_a_command_is_waited_for_until_what_it_printed_has_come() {
        let dir = std::env::temp_dir().join(format!("terminal-ended-{}", std::process::id()));
        let bells = dir.join("bells");
        std::fs::create_dir_all(&bells).expect("bells");
        let mut child = Command::new("/bin/sh")
            .args(["-c", "exit 3"])
            .spawn()
            .expect("a command");
        let pid = child.id();
        assert!(gone(pid, std::time::Duration::from_secs(10)));
        let screen = Arc::new(Screen {
            text: Mutex::new(String::new()),
            closed: AtomicBool::new(false),
            idle: AtomicBool::new(false),
        });
        let terminal = Terminal {
            master: None,
            wake: None,
            child: std::mem::replace(
                &mut child,
                Command::new("/bin/true").spawn().expect("a command"),
            ),
            line: String::new(),
            screen: Arc::clone(&screen),
            bells: bells.clone(),
        };
        assert!(terminal.peek().is_none(), "ended, and nothing has come");
        let (shown, dir_of_bells) = (Arc::clone(&screen), bells.clone());
        let late = std::thread::spawn(move || {
            let began = std::time::Instant::now();
            while std::fs::read_dir(&dir_of_bells).map_or(true, |mut d| d.next().is_none())
                && began.elapsed() < std::time::Duration::from_secs(5)
            {
                std::thread::yield_now();
            }
            shown
                .text
                .lock()
                .expect("not poisoned")
                .push_str("late\r\n");
            shown.idle.store(true, Ordering::SeqCst);
            let _ = crate::stand_in::ring_all(&dir_of_bells);
        });
        let ran = terminal
            .ended(std::time::Duration::from_secs(10))
            .expect("it ended and showed");
        late.join().expect("the text came");
        let _ = child.wait();
        assert_eq!(ran.code, Some(3));
        assert!(ran.said().contains("late"), "{}", ran.said());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A screen that is not empty is not yet complete: the program printed a line, waited, printed a second and is gone, and the reader
    /// has read the first only. The reader is held back (here: it is the test) until `ended` is waiting, so that the order holds.
    #[test]
    fn a_screen_with_a_line_is_not_complete_until_the_reader_has_read_to_the_end() {
        let dir = std::env::temp_dir().join(format!("terminal-complete-{}", std::process::id()));
        let bells = dir.join("bells");
        std::fs::create_dir_all(&bells).expect("bells");
        let child = Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .spawn()
            .expect("a command");
        assert!(gone(child.id(), std::time::Duration::from_secs(10)));
        let screen = Arc::new(Screen {
            text: Mutex::new("first\r\n".to_owned()),
            closed: AtomicBool::new(false),
            idle: AtomicBool::new(false),
        });
        let terminal = Terminal {
            master: None,
            wake: None,
            child,
            line: String::new(),
            screen: Arc::clone(&screen),
            bells: bells.clone(),
        };
        assert!(terminal.peek().is_none(), "gone, the reader not at the end");
        assert!(terminal.busy(), "not done until the screen is complete");
        let (shown, dir_of_bells) = (Arc::clone(&screen), bells.clone());
        let late = std::thread::spawn(move || {
            let began = std::time::Instant::now();
            while std::fs::read_dir(&dir_of_bells).map_or(true, |mut d| d.next().is_none())
                && began.elapsed() < std::time::Duration::from_secs(5)
            {
                std::thread::yield_now();
            }
            shown
                .text
                .lock()
                .expect("not poisoned")
                .push_str("second\r\n");
            shown.idle.store(true, Ordering::SeqCst);
            let _ = crate::stand_in::ring_all(&dir_of_bells);
        });
        let ran = terminal
            .ended(std::time::Duration::from_secs(10))
            .expect("it ended and showed");
        late.join().expect("the text came");
        assert!(
            ran.said().contains("first") && ran.said().contains("second"),
            "{}",
            ran.said()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The reader is idle from before, the program is gone, and its last text still lies unread on the master: not complete. (A pipe
    /// stands for the master.)
    #[test]
    fn a_screen_is_not_complete_while_the_master_holds_unread_text() {
        let child = Command::new("/bin/sh")
            .args(["-c", "exit 0"])
            .spawn()
            .expect("a command");
        assert!(gone(child.id(), std::time::Duration::from_secs(10)));
        let mut ends = [0; 2];
        // SAFETY: `pipe` fills the two descriptors on success.
        assert_eq!(unsafe { libc::pipe(ends.as_mut_ptr()) }, 0);
        // SAFETY: `pipe` made these descriptors and nothing else owns them.
        let (read, mut write) = unsafe { (File::from_raw_fd(ends[0]), File::from_raw_fd(ends[1])) };
        let terminal = Terminal {
            master: Some(read),
            wake: None,
            child,
            line: String::new(),
            screen: Arc::new(Screen {
                text: Mutex::new("first\r\n".to_owned()),
                closed: AtomicBool::new(false),
                idle: AtomicBool::new(true),
            }),
            bells: std::env::temp_dir(),
        };
        assert!(terminal.complete(), "nothing unread, idle, text");
        write.write_all(b"second\r\n").expect("written");
        assert!(!terminal.complete(), "unread text on the master");
        assert!(terminal.peek().is_none());
    }
}
