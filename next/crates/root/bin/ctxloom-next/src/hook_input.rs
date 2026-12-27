//! What a hook is told on its standard input, read within a bound. A hook must never hold its agent up: an agent that does
//! not close the pipe, or sends without end, is not waited for. What was read is still passed on, and the cut is said (on
//! the hook's warning channel), so that the event is not lost in silence.

use std::os::fd::RawFd;
use std::time::{Duration, Instant};

/// How long a hook waits for its input to end. The agent writes the event whole and closes the pipe at once.
pub const WITHIN: Duration = Duration::from_secs(5);

/// The most a hook reads: past it the rest is dropped. [inferred] An event holds a tool's result, which may be large.
pub const MOST: usize = 32 * 1024 * 1024;

/// Why the input was not read to its end.
#[derive(Debug, PartialEq, Eq)]
pub enum Cut {
    /// The input did not end within the bound.
    NotEnded { seconds: u64 },
    /// The input was longer than the most that is read.
    TooLong { most: usize },
    /// The system refused the read.
    Failed(String),
}

impl Cut {
    /// What is said of it.
    pub fn why(&self) -> String {
        match self {
            Cut::NotEnded { seconds } => format!("it did not end within {seconds} s"),
            Cut::TooLong { most } => format!("it is longer than {most} bytes"),
            Cut::Failed(why) => why.clone(),
        }
    }
}

/// What was read, and why it stops where it does when it is not the whole.
#[derive(Debug, PartialEq, Eq)]
pub struct Input {
    pub bytes: Vec<u8>,
    pub cut: Option<Cut>,
}

/// Reads `fd` until it ends, for at most `within` and `most` bytes.
pub fn read(fd: RawFd, within: Duration, most: usize) -> Input {
    let deadline = Instant::now() + within;
    let mut bytes = Vec::new();
    let mut chunk = vec![0_u8; 64 * 1024];
    let cut = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break Some(Cut::NotEnded {
                seconds: within.as_secs(),
            });
        }
        let mut poll = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let millis = i32::try_from(left.as_millis().min(i32::MAX as u128)).unwrap_or(i32::MAX);
        // SAFETY: one valid pollfd, and a count of one.
        let ready = unsafe { libc::poll(&raw mut poll, 1, millis) };
        if ready < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            break Some(Cut::Failed(error.to_string()));
        }
        if ready == 0 {
            continue;
        }
        // SAFETY: `chunk` is a buffer of the length given, and the descriptor is open for the call; the read does not
        // block, for the poll said there is something to read (or the end).
        let read = unsafe { libc::read(fd, chunk.as_mut_ptr().cast(), chunk.len()) };
        match usize::try_from(read) {
            Ok(0) => break None,
            Ok(count) => {
                let room = most - bytes.len();
                bytes.extend_from_slice(&chunk[..count.min(room)]);
                if count > room {
                    break Some(Cut::TooLong { most });
                }
            }
            Err(_) => {
                let error = std::io::Error::last_os_error();
                if error.kind() != std::io::ErrorKind::Interrupted {
                    break Some(Cut::Failed(error.to_string()));
                }
            }
        }
    };
    Input { bytes, cut }
}

#[cfg(test)]
#[path = "hook_input.test.rs"]
mod tests;
