//! The system's side of ending a process, on Linux: a process is held as a descriptor (`pidfd_open`), signalled through it
//! (`pidfd_send_signal`) and waited for by polling it, which is readable once the process has exited. What `/proc` says is
//! read through the file-system seam.

use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use file_system::Fs;

use super::{Kernel, Signal, Stat};

/// The real system.
pub struct Linux {
    fs: Arc<dyn Fs>,
}

impl Linux {
    pub fn new(fs: Arc<dyn Fs>) -> Linux {
        Linux { fs }
    }
}

/// What `/proc/<pid>/stat` says: `pid (name) state ppid group session ... starttime ...`; the name may hold spaces and
/// parentheses, so the fields count from the last `)`. The start is the 22nd field, in ticks since boot.
pub(crate) fn parse_stat(text: &str) -> Option<Stat> {
    let (_, rest) = text.rsplit_once(')')?;
    let fields: Vec<&str> = rest.split_whitespace().collect();
    Some(Stat {
        zombie: matches!(*fields.first()?, "Z" | "X"),
        ppid: fields.get(1)?.parse().ok()?,
        group: fields.get(2)?.parse().ok()?,
        session: fields.get(3)?.parse().ok()?,
        started: (*fields.get(19)?).to_string(),
    })
}

/// Whether `text` is of a process that is over and just being cleared away by its parent's wait: the kernel has let go of its
/// group and session by then and says -1 for both, in a file that can still be read for a moment. Such a process is there no more.
pub(crate) fn cleared_away(text: &str) -> bool {
    text.rsplit_once(')').is_some_and(|(_, rest)| {
        let mut ids = rest.split_whitespace().skip(2).take(2);
        ids.next() == Some("-1") && ids.next() == Some("-1")
    })
}

#[cfg(target_os = "linux")]
mod linux {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::time::Instant;

    use super::*;

    impl Kernel for Linux {
        type Handle = OwnedFd;

        fn open(&self, pid: u32) -> io::Result<Option<OwnedFd>> {
            // SAFETY: a system call that takes numbers and gives a new descriptor of ours, or -1.
            let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, libc::c_long::from(pid), 0) };
            if raw < 0 {
                let error = io::Error::last_os_error();
                return match error.raw_os_error() {
                    // A number that is a thread's, not a process's, is refused as invalid: it is nobody's to hold.
                    Some(libc::ESRCH | libc::EINVAL) => Ok(None),
                    _ => Err(error),
                };
            }
            let fd = i32::try_from(raw).map_err(|_| io::Error::other("descriptor out of range"))?;
            // SAFETY: `fd` is open and owned by nobody else.
            Ok(Some(unsafe { OwnedFd::from_raw_fd(fd) }))
        }

        fn stat(&self, pid: u32) -> io::Result<Option<Stat>> {
            match self
                .fs
                .read_to_string(Path::new(&format!("/proc/{pid}/stat")))
            {
                Ok(text) if cleared_away(&text) => Ok(None),
                Ok(text) => parse_stat(&text).map(Some).ok_or_else(|| {
                    io::Error::other(format!("/proc/{pid}/stat is not in a known form"))
                }),
                // A process that exits between the listing and the read has no such file; so has a number in use by none.
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(e) if e.raw_os_error() == Some(libc::ESRCH) => Ok(None),
                Err(e) => Err(e),
            }
        }

        fn signal(&self, handle: &OwnedFd, signal: Signal) -> io::Result<bool> {
            let number = match signal {
                Signal::Stop => libc::SIGTERM,
                Signal::Kill => libc::SIGKILL,
            };
            // SAFETY: a descriptor that is open for as long as `handle` lives, a signal number and no siginfo.
            let sent = unsafe {
                libc::syscall(
                    libc::SYS_pidfd_send_signal,
                    handle.as_raw_fd(),
                    number,
                    std::ptr::null::<libc::siginfo_t>(),
                    0,
                )
            };
            if sent == 0 {
                return Ok(true);
            }
            let error = io::Error::last_os_error();
            match error.raw_os_error() {
                Some(libc::ESRCH) => Ok(false),
                _ => Err(error),
            }
        }

        fn exited(&self, handles: &[&OwnedFd], within: Duration) -> io::Result<Vec<bool>> {
            let deadline = Instant::now() + within;
            let mut done = vec![false; handles.len()];
            loop {
                let mut polls: Vec<libc::pollfd> = handles
                    .iter()
                    .map(|h| libc::pollfd {
                        fd: h.as_raw_fd(),
                        events: libc::POLLIN,
                        revents: 0,
                    })
                    .collect();
                let left = deadline.saturating_duration_since(Instant::now());
                let millis =
                    i32::try_from(left.as_millis().min(i32::MAX as u128)).unwrap_or(i32::MAX);
                let count = libc::nfds_t::try_from(polls.len()).unwrap_or(0);
                // SAFETY: `polls` is a valid array of `count` entries for the whole call.
                let ready = unsafe { libc::poll(polls.as_mut_ptr(), count, millis) };
                if ready < 0 {
                    let error = io::Error::last_os_error();
                    if error.kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    return Err(error);
                }
                for (flag, poll) in done.iter_mut().zip(&polls) {
                    *flag = poll.revents != 0;
                }
                if done.iter().all(|d| *d) || Instant::now() >= deadline {
                    return Ok(done);
                }
            }
        }

        fn pids(&self) -> io::Result<Vec<u32>> {
            // The names only. `Fs::read_dir` also asks what each entry is, and a process that exits in between fails the whole
            // listing: ending one agent would fail because another process of the machine ended.
            #[expect(
                clippy::disallowed_methods,
                reason = "a listing of names, which `Fs` does not have"
            )]
            let entries = std::fs::read_dir("/proc")?;
            entries
                .filter_map(|entry| match entry {
                    Ok(entry) => Some(Ok(entry.file_name().to_str()?.parse().ok()?)),
                    Err(e) => Some(Err(e)),
                })
                .collect()
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod elsewhere {
    use super::*;

    fn unsupported<T>() -> io::Result<T> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "ending a leftover agent is known only on Linux",
        ))
    }

    impl Kernel for Linux {
        type Handle = ();
        fn open(&self, _: u32) -> io::Result<Option<()>> {
            unsupported()
        }
        fn stat(&self, _: u32) -> io::Result<Option<Stat>> {
            unsupported()
        }
        fn signal(&self, _: &(), _: Signal) -> io::Result<bool> {
            unsupported()
        }
        fn exited(&self, _: &[&()], _: Duration) -> io::Result<Vec<bool>> {
            unsupported()
        }
        fn pids(&self) -> io::Result<Vec<u32>> {
            unsupported()
        }
    }
}
