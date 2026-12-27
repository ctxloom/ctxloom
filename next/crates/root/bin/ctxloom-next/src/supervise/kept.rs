//! A program the supervisor keeps, as a real process.
//!
//! - It is started with a lock file as its standard input: the lock is held on the open file, which the program inherits and
//!   the supervisor lets go of, so the lock is held for as long as the program lives, whoever of the two dies first.
//! - It is in a process group of its own and writes to a log file, so nothing that happens to the supervisor (a terminal's
//!   interrupt, a closed pipe) happens to it.
//! - Its number and start time are put in a record. A supervisor that finds the record, the lock held, and the number still
//!   that process (by its start time) takes the program over: never by name, never by number alone.

use std::fs::File;
use std::io;
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use file_system::{Fs, Open};
use futures::future::BoxFuture;
use os::{LockKind, Mode};
use seat_host::KeptFiles;
use seat_ports::{Moment, Moments, Process};
use supervisor::{Program, Running};
use tokio::sync::oneshot;

use super::process::{identity_of, read_record, signal, write_record};

/// The command to start, made ready each time (the bus's config is written then).
pub type Prepare = Box<dyn Fn() -> Result<std::process::Command, String> + Send + Sync>;

/// The steps of a start, each a moment where a scenario may kill the supervisor: the lock taken, the program running, its
/// identity read, its record written.
pub const LOCKED: Moment = Moment::new("kept-locked");
pub const SPAWNED: Moment = Moment::new("kept-spawned");
pub const IDENTIFIED: Moment = Moment::new("kept-identified");
pub const RECORDED: Moment = Moment::new("kept-recorded");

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
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        let child = tokio::process::Command::from(command)
            .spawn()
            .map_err(|e| format!("its start: {e}"))?;
        // The command held the lock: it is dropped here, and only the program holds it now.
        self.moments.reached(SPAWNED);
        let pid = child.id().ok_or("it ended as it started")?;
        let who = identity_of(self.fs.as_ref(), pid).ok_or("it ended as it started")?;
        self.moments.reached(IDENTIFIED);
        write_record(self.fs.as_ref(), &self.files.record, &who)
            .map_err(|e| format!("its record: {e}"))?;
        self.moments.reached(RECORDED);
        Ok(Box::new(Spawned {
            child,
            who,
            fs: Arc::clone(&self.fs),
        }))
    }
}

impl Program for Kept {
    fn name(&self) -> &str {
        self.name
    }

    fn adopt(&self) -> Option<Box<dyn Running>> {
        let who = read_record(self.fs.as_ref(), &self.files.record)?;
        let same = identity_of(self.fs.as_ref(), who.pid)?.started == who.started;
        if !same || !self.held() {
            return None;
        }
        let gone = watch_lock(self.fs.as_ref(), &self.files.lock).ok()?;
        Some(Box::new(Found {
            who,
            gone,
            fs: Arc::clone(&self.fs),
        }))
    }

    fn start(&self) -> Result<Box<dyn Running>, String> {
        self.spawn()
    }
}

/// Asks the program to end, and makes it if it has not ended within `grace`.
async fn ask_then_make(
    fs: &dyn Fs,
    who: &Process,
    grace: Duration,
    ended: impl std::future::Future<Output = ()>,
) {
    tokio::pin!(ended);
    let _ = signal(fs, who, libc::SIGTERM);
    if tokio::time::timeout(grace, &mut ended).await.is_err() {
        let _ = signal(fs, who, libc::SIGKILL);
        ended.await;
    }
}

/// A child of ours.
struct Spawned {
    child: tokio::process::Child,
    who: Process,
    fs: Arc<dyn Fs>,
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
            ask_then_make(self.fs.as_ref(), &self.who, grace, ended).await;
        })
    }
}

/// A program that an earlier supervisor started: it ended when its lock is free.
struct Found {
    who: Process,
    gone: oneshot::Receiver<()>,
    fs: Arc<dyn Fs>,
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
            ask_then_make(self.fs.as_ref(), &self.who, grace, ended).await;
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
