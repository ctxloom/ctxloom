//! A program the supervisor keeps, as a real process.
//!
//! - It is started with a lock file as its standard input: the lock is held on the open file, which the program inherits and
//!   the supervisor lets go of, so the lock is held for as long as the program lives, whoever of the two dies first.
//! - It is in a process group of its own and writes to a log file, so nothing that happens to the supervisor (a terminal's
//!   interrupt, a closed pipe) happens to it.
//! - Its number and start time are put in a record. A supervisor that finds the record, the lock held, and the number still
//!   that process (by its start time) takes the program over: never by name, never by number alone.
//! - The record stands before the program runs. The process is made and, before it executes the program, waits in the
//!   child for a byte from the supervisor, which it gets once the record is written; a supervisor that dies first closes
//!   the channel, and the child ends without ever running the program (so it never holds the lock for nobody). The two
//!   ends of a start that leaves something are therefore only: nothing running, or a program with its record.
//! - Signals go through the process held by its descriptor ([`Pinned`]), never by its number.

use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use file_system::{Fs, Open};
use futures::future::BoxFuture;
use os::{LockKind, Mode};
use supervisor::{Program, Running};
use tokio::sync::oneshot;
use worker_host::{KeptFiles, Pinned};
use worker_ports::{Moment, Moments, NoMoments};

use super::process::{hold, identity_of, read_record, write_record};

/// The command to start, made ready each time (whatever it needs is written then).
pub type Prepare = Box<dyn Fn() -> Result<std::process::Command, String> + Send + Sync>;

/// The steps of a start, each a moment where a scenario may kill the supervisor: the lock taken, the process made (held
/// before the program runs), its identity read, its record written, the program let go.
pub const LOCKED: Moment = Moment::new("kept-locked");
pub const SPAWNED: Moment = Moment::new("kept-spawned");
pub const IDENTIFIED: Moment = Moment::new("kept-identified");
pub const RECORDED: Moment = Moment::new("kept-recorded");
/// The program was let go: it runs, and its record stands.
pub const RELEASED: Moment = Moment::new("kept-released");

pub struct Kept {
    name: &'static str,
    fs: Arc<dyn Fs>,
    files: KeptFiles,
    prepare: Prepare,
    moments: Arc<dyn Moments>,
}

impl Kept {
    pub fn new(
        name: &'static str,
        fs: Arc<dyn Fs>,
        files: KeptFiles,
        prepare: Prepare,
        moments: Arc<dyn Moments>,
    ) -> Kept {
        Kept {
            name,
            fs,
            files,
            prepare,
            moments,
        }
    }

    /// A program that may have been left by a supervisor that is gone: only to be found (`adopt`) and ended, never started.
    pub fn leftover(fs: Arc<dyn Fs>, files: KeptFiles) -> Kept {
        Kept::new(
            "leftover",
            fs,
            files,
            Box::new(|| Err("a leftover is not started".to_string())),
            Arc::new(NoMoments),
        )
    }

    fn open_lock(&self) -> io::Result<File> {
        if let Some(dir) = self.files.lock.parent() {
            self.fs.create_dir_all(dir, Mode::from_bits(0o700))?;
        }
        self.fs
            .open(&self.files.lock, Open::Create(Mode::PRIVATE_FILE))
    }

    /// Whether some process holds the lock: it is taken to see, and let go at once.
    fn held(&self) -> bool {
        self.open_lock()
            .and_then(|file| self.fs.os().try_lock(&file, LockKind::Exclusive))
            .is_ok_and(|taken| !taken)
    }

    fn spawn(&self) -> Result<Box<dyn Running>, String> {
        let mut command = (self.prepare)()?;
        let lock = self.open_lock().map_err(|e| format!("its lock: {e}"))?;
        if !self
            .fs
            .os()
            .try_lock(&lock, LockKind::Exclusive)
            .map_err(|e| format!("its lock: {e}"))?
        {
            return Err("the one before it still holds its lock".to_string());
        }
        self.moments.reached(LOCKED);
        let log = self
            .fs
            .open(&self.files.log, Open::Append(Mode::PRIVATE_FILE))
            .map_err(|e| format!("its log: {e}"))?;
        let log2 = log.try_clone().map_err(|e| format!("its log: {e}"))?;
        command
            .stdin(Stdio::from(lock))
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(log2));
        command.process_group(0);
        let (mine, theirs) = UnixStream::pair().map_err(|e| format!("its start: {e}"))?;
        wait_for_release(&mut command, &mine, &theirs);
        let handle = tokio::runtime::Handle::current();
        let mut command = tokio::process::Command::from(command);
        // The start returns once the program is running, which is after it was let go: so it is made on a thread, while
        // this one writes the record. The command held the lock and is dropped with the thread: only the program holds it.
        let (child, pinned) = std::thread::scope(|scope| {
            let made = scope.spawn(move || {
                let _in = handle.enter();
                let child = command.spawn();
                drop(theirs);
                child
            });
            let pinned = self.record_then_release(mine);
            let child = made.join().map_err(|_| "its start: panicked".to_string())?;
            let child = child.map_err(|e| match e.kind() {
                io::ErrorKind::BrokenPipe => {
                    "its start: the supervisor's channel to it closed before it was let go"
                        .to_string()
                }
                _ => format!("its start: {e}"),
            })?;
            Ok::<_, String>((child, pinned?))
        })?;
        Ok(Box::new(Spawned { child, pinned }))
    }

    /// With the process made and waiting: its number, its identity, its record, then the byte that lets it go. A failure
    /// or a death on the way drops `channel`, which ends the process without the program having run. It is held fast while it
    /// waits, so that a program that ends as soon as it runs is one that ended, not one that could not be started.
    fn record_then_release(&self, mut channel: UnixStream) -> Result<Pinned, String> {
        let mut pid = [0_u8; 4];
        channel
            .read_exact(&mut pid)
            .map_err(|_| "it ended as it started".to_string())?;
        self.moments.reached(SPAWNED);
        let who = identity_of(&self.fs, u32::from_ne_bytes(pid)).ok_or("it ended as it started")?;
        let pinned = hold(&self.fs, &who).ok_or("it ended as it started")?;
        self.moments.reached(IDENTIFIED);
        write_record(self.fs.as_ref(), &self.files.record, &who)
            .map_err(|e| format!("its record: {e}"))?;
        self.moments.reached(RECORDED);
        channel
            .write_all(&[1])
            .map_err(|e| format!("its start: {e}"))?;
        self.moments.reached(RELEASED);
        Ok(pinned)
    }
}

/// Makes `command`'s process, between its creation and the program, tell its number over `theirs` and wait for a byte on it.
/// `mine` is the supervisor's end: the process closes its copy, so that the supervisor's death is the end of the channel.
/// A process that does not get its byte (the channel ended) ends with an error and never runs the program.
fn wait_for_release(command: &mut Command, mine: &UnixStream, theirs: &UnixStream) {
    let (mine, theirs) = (mine.as_raw_fd(), theirs.as_raw_fd());
    // SAFETY: the closure runs in the new process between fork and exec, and calls only close, getpid, write and read, which
    // are async-signal-safe, on descriptors that were open in the supervisor when it forked; it allocates nothing.
    unsafe {
        command.pre_exec(move || {
            libc::close(mine);
            let pid = libc::getpid().to_ne_bytes();
            if libc::write(theirs, pid.as_ptr().cast(), pid.len()) != 4 {
                return Err(io::Error::from_raw_os_error(libc::EPIPE));
            }
            let mut go = 0_u8;
            loop {
                match libc::read(theirs, std::ptr::addr_of_mut!(go).cast(), 1) {
                    1 => return Ok(()),
                    -1 if *libc::__errno_location() == libc::EINTR => {}
                    _ => return Err(io::Error::from_raw_os_error(libc::EPIPE)),
                }
            }
        });
    }
}

impl Program for Kept {
    fn name(&self) -> &str {
        self.name
    }

    fn adopt(&self) -> Option<Box<dyn Running>> {
        let who = read_record(self.fs.as_ref(), &self.files.record)?;
        // Held first, and its start compared after: what is signalled later is this process or none.
        let pinned = hold(&self.fs, &who)?;
        if !self.held() {
            return None;
        }
        let gone = watch_lock(self.fs.as_ref(), &self.files.lock).ok()?;
        Some(Box::new(Found { pinned, gone }))
    }

    fn start(&self) -> Result<Box<dyn Running>, String> {
        self.spawn()
    }
}

/// Asks the program to end, and makes it if it has not ended within `grace`.
async fn ask_then_make(
    pinned: &Pinned,
    grace: Duration,
    ended: impl std::future::Future<Output = ()>,
) {
    tokio::pin!(ended);
    let _ = pinned.terminate();
    if tokio::time::timeout(grace, &mut ended).await.is_err() {
        let _ = pinned.kill();
        ended.await;
    }
}

/// A child of ours.
struct Spawned {
    child: tokio::process::Child,
    pinned: Pinned,
}

impl Running for Spawned {
    fn ended(&mut self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let _ = self.child.wait().await;
        })
    }

    fn end(&mut self, grace: Duration) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let ended = async {
                let _ = self.child.wait().await;
            };
            ask_then_make(&self.pinned, grace, ended).await;
        })
    }
}

/// A program that an earlier supervisor started: it ended when its lock is free.
struct Found {
    pinned: Pinned,
    gone: oneshot::Receiver<()>,
}

impl Running for Found {
    fn ended(&mut self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let _ = (&mut self.gone).await;
        })
    }

    fn end(&mut self, grace: Duration) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            let ended = async {
                let _ = (&mut self.gone).await;
            };
            ask_then_make(&self.pinned, grace, ended).await;
        })
    }
}

/// A thread that waits for the lock to be free, and says so when it is. The lock is let go again before it says.
fn watch_lock(fs: &dyn Fs, lock: &Path) -> io::Result<oneshot::Receiver<()>> {
    let file = fs.open(lock, Open::Read)?;
    let (said, heard) = oneshot::channel();
    std::thread::spawn(move || {
        wait_free(&file);
        drop(file);
        let _ = said.send(());
    });
    Ok(heard)
}

/// Blocks until the lock on `file` can be taken: whoever held it is gone.
fn wait_free(file: &File) {
    use std::os::fd::AsRawFd;
    loop {
        // SAFETY: flock takes a descriptor that `file` keeps open for the whole call, and an integer.
        let taken = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        if taken == 0 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return;
        }
    }
}

#[cfg(test)]
#[path = "kept.test.rs"]
mod tests;
