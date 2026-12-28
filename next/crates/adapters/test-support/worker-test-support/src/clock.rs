use std::fs::{self, File, OpenOptions};
use std::io::{self, ErrorKind};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures::channel::oneshot;
use futures::future::BoxFuture;

use crate::pipes::{ring, ring_all, wait_for_listeners, Pipe};
use worker_ports::{At, Clock};

/// Where the clock of a home starts: 2027-01-01T00:00:00Z, so that no scenario depends on the day it runs.
const START_SECONDS: u64 = 1_798_761_600;

/// The clock of a test home: one time for every process that opens the same home, that stands still until a scenario
/// moves it. A sleeper in any process wakes when the time it waits for has come, through a pipe that [`SharedClock::set`]
/// rings; nothing polls.
#[derive(Clone, Debug)]
pub struct SharedClock {
    dir: PathBuf,
}

impl SharedClock {
    /// The clock of `home`, made at the start time if this is the first to open it.
    pub fn open(home: &Path) -> io::Result<SharedClock> {
        let dir = home.join("clock");
        fs::create_dir_all(dir.join("sleepers"))?;
        fs::create_dir_all(dir.join("due"))?;
        let clock = SharedClock { dir };
        let time = clock.dir.join("time");
        if !time.exists() {
            let tmp = clock.dir.join(format!("time.{}", std::process::id()));
            fs::write(
                &tmp,
                Duration::from_secs(START_SECONDS).as_millis().to_string(),
            )?;
            // Linking is atomic and refuses a second: a reader never sees a time half written.
            match fs::hard_link(&tmp, &time) {
                Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
                _ => {}
            }
            fs::remove_file(&tmp)?;
        }
        Ok(clock)
    }

    fn read(&self) -> io::Result<At> {
        let text = fs::read_to_string(self.dir.join("time"))?;
        let millis: u64 = text
            .trim()
            .parse()
            .map_err(|e| io::Error::new(ErrorKind::InvalidData, e))?;
        Ok(At::from_unix(Duration::from_millis(millis)))
    }

    /// Moves the clock to `to`, back or forward, and wakes the sleepers of every process.
    pub fn set(&self, to: At) -> io::Result<()> {
        let tmp = self.dir.join(format!("time.{}", std::process::id()));
        fs::write(&tmp, to.since_epoch().as_millis().to_string())?;
        fs::rename(&tmp, self.dir.join("time"))?;
        ring_all(&self.dir.join("sleepers")).map(|_| ())
    }

    /// Moves the clock forward by `by` and returns the new time. Two movers at once each add their own.
    pub fn advance(&self, by: Duration) -> io::Result<At> {
        let lock: File = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.dir.join("lock"))?;
        // SAFETY: the descriptor is open for as long as `lock` lives, which is past the end of this function; closing it
        // lets go of the lock.
        if unsafe { libc::flock(lock.as_raw_fd(), libc::LOCK_EX) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let to = self
            .read()?
            .checked_add(by)
            .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "the time overflows"))?;
        self.set(to)?;
        Ok(to)
    }

    /// The moments that sleepers of any process wait for, and that are still in the future. A sleeper whose process is gone is not
    /// counted.
    pub fn dues(&self) -> Vec<At> {
        let Ok(now) = self.read() else {
            return Vec::new();
        };
        let Ok(entries) = fs::read_dir(self.dir.join("due")) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|entry| {
                let at = fs::read_to_string(entry.path())
                    .ok()
                    .and_then(|t| t.trim().parse::<u64>().ok())
                    .map(|ms| At::from_unix(Duration::from_millis(ms)))?;
                let pipe = self.dir.join("sleepers").join(entry.file_name());
                (at > now && pipe.exists()).then_some(at)
            })
            .collect()
    }

    /// The earliest moment that a sleeper of any process waits for, and that is still in the future: what a scenario moves the clock
    /// to when it lets "each wait" pass.
    pub fn next_due(&self) -> Option<At> {
        self.dues().into_iter().min()
    }

    /// Blocks until `count` sleepers, of any process, wait on this clock: a scenario moves the clock when the thing it
    /// tests is asleep, not before.
    pub fn wait_for_sleepers(&self, count: usize) -> io::Result<()> {
        wait_for_listeners(
            &self.dir.join("sleepers"),
            &self.dir.join("watchers"),
            count,
        )
    }
}

/// Ends a sleeper's thread when its future is dropped before the time came.
struct Cancel {
    cancelled: Arc<AtomicBool>,
    wake: PathBuf,
}

impl Drop for Cancel {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let _ = ring(&self.wake);
    }
}

impl Clock for SharedClock {
    fn now(&self) -> At {
        self.read().expect("the test clock is readable")
    }

    /// Registers the sleeper when called, not when first polled, so a scenario that sees the sleeper sees a registered one.
    fn sleep_until(&self, at: At) -> BoxFuture<'_, ()> {
        let (done, wait) = oneshot::channel::<()>();
        let cancelled = Arc::new(AtomicBool::new(false));
        // Listening before looking at the time: a move that comes between the two rings this pipe.
        let pipe =
            Pipe::create(&self.dir.join("sleepers")).expect("the test clock registers a sleeper");
        let due = self
            .dir
            .join("due")
            .join(pipe.path().file_name().unwrap_or_default());
        let _ = fs::write(&due, at.since_epoch().as_millis().to_string());
        let guard = Cancel {
            cancelled: Arc::clone(&cancelled),
            wake: pipe.path().to_owned(),
        };
        let _ = ring_all(&self.dir.join("watchers"));
        let clock = self.clone();
        std::thread::spawn(move || {
            // Its moment is not waited for any more, however the thread ends.
            struct Due(PathBuf);
            impl Drop for Due {
                fn drop(&mut self) {
                    let _ = fs::remove_file(&self.0);
                }
            }
            let _due = Due(due);
            while !cancelled.load(Ordering::SeqCst) && clock.now() < at {
                if pipe.wait().is_err() {
                    return;
                }
            }
            let _ = done.send(());
        });
        Box::pin(async move {
            let _ = wait.await;
            drop(guard);
        })
    }
}
