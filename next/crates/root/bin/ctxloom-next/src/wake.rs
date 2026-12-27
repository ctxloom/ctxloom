//! What tells a waiting program that the thing it waits for may have happened, so that it never looks at an interval:
//! the system says when a file appears in a folder (inotify), and a pipe says when a process it started has ended.
//!
//! Linux only, as the process identity of the supervisor already is (`/proc`).

use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::Path;

use tokio::io::unix::AsyncFd;

/// What came first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Woke {
    /// A file was made or put in place in the folder.
    Folder,
    /// The process whose end was asked about has ended.
    Ended,
}

/// A folder watched, and a pipe that a thread rings when a process ends.
pub struct Wake {
    folder: AsyncFd<OwnedFd>,
    ends: AsyncFd<OwnedFd>,
    rings: OwnedFd,
}

fn check(result: libc::c_int) -> io::Result<libc::c_int> {
    match result {
        -1 => Err(io::Error::last_os_error()),
        n => Ok(n),
    }
}

/// The descriptor, watched by the runtime.
fn registered(fd: OwnedFd) -> io::Result<AsyncFd<OwnedFd>> {
    // SAFETY: an `OwnedFd` is a valid, open descriptor that nothing else closes, and it stays the same one until dropped.
    unsafe { AsyncFd::register(fd) }.map_err(|e| e.into_parts().1)
}

impl Wake {
    /// Watches `dir`, which must exist. What is put there from now on is seen, also before the first wait.
    pub fn new(dir: &Path) -> io::Result<Wake> {
        let path = std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(dir.as_os_str()))
            .map_err(io::Error::other)?;
        // SAFETY: inotify_init1 takes flags only; the descriptor it returns is ours alone and is owned at once.
        let watch = unsafe {
            OwnedFd::from_raw_fd(check(libc::inotify_init1(
                libc::IN_CLOEXEC | libc::IN_NONBLOCK,
            ))?)
        };
        // SAFETY: the descriptor is open for the whole call and the path is a NUL-ended string that outlives it.
        check(unsafe {
            libc::inotify_add_watch(
                watch.as_raw_fd(),
                path.as_ptr(),
                libc::IN_CREATE | libc::IN_MOVED_TO | libc::IN_CLOSE_WRITE,
            )
        })?;
        let mut ends = [0 as RawFd; 2];
        // SAFETY: pipe2 fills the two integers of an array that has room for them.
        check(unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) })?;
        // SAFETY: pipe2 made both descriptors, nobody else has them.
        let (read, write) =
            unsafe { (OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1])) };
        Ok(Wake {
            folder: registered(watch)?,
            ends: registered(read)?,
            rings: write,
        })
    }

    /// The end of the pipe that says a process has ended: written to once, by whoever waits for the process.
    pub fn ring(&self) -> io::Result<impl FnOnce() + Send + 'static> {
        let mut writer = std::fs::File::from(self.rings.try_clone()?);
        Ok(move || {
            let _ = writer.write_all(b"x");
        })
    }

    /// Waits for what comes first: a file in the folder, or (when `watch_end`) the end of the process.
    pub async fn next(&self, watch_end: bool) -> io::Result<Woke> {
        tokio::select! {
            ready = self.folder.readable() => {
                let mut guard = ready?;
                // What was told is read away, so the next wait is for something new.
                while guard
                    .try_io(|fd| {
                        let mut sink = [0u8; 512];
                        // SAFETY: the buffer is ours and its length is passed; the descriptor is open.
                        let n = unsafe { libc::read(fd.as_raw_fd(), sink.as_mut_ptr().cast(), sink.len()) };
                        usize::try_from(n).map_err(|_| io::Error::last_os_error())
                    })
                    .is_ok_and(|read| read.is_ok())
                {}
                Ok(Woke::Folder)
            }
            ready = self.ends.readable(), if watch_end => {
                let _ = ready?;
                Ok(Woke::Ended)
            }
        }
    }
}
