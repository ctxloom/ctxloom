use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::future::BoxFuture;
use worker_ports::{At, Clock};

/// The real clock: the wall clock of the machine.
///
/// Its sleep ends when the wall clock reaches the moment, also when the machine was suspended meanwhile
/// or somebody set the clock. tokio's own sleep counts a clock that stands still while the machine sleeps
/// (`CLOCK_MONOTONIC`), so a wait of an hour begun before a night's suspend would end an hour after the
/// machine woke. Today's code has no such sleep (it compares the wall clock at each look), so this is
/// new: on Linux a timer on the realtime clock at an absolute time, which fires at once on resume when
/// its time has passed and is cancelled when the clock is set (then the time is looked at again).
/// Elsewhere the wait is cut into spans of at most a minute and the wall clock looked at after each `[inferred]`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> At {
        At::from_unix(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default(),
        )
    }

    fn sleep_until(&self, at: At) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            while self.now() < at {
                if wait_for_wall_clock(at.since_epoch()).await.is_err() {
                    // No timer to be had (out of descriptors, say): the next best thing.
                    let left = at.since_epoch().saturating_sub(self.now().since_epoch());
                    tokio::time::sleep(left.min(SPAN)).await;
                }
            }
        })
    }
}

/// The longest a wait is trusted to the monotonic clock.
const SPAN: Duration = Duration::from_secs(60);

/// Returns when the wall clock has reached `at`, or when it was set (the caller looks again).
#[cfg(target_os = "linux")]
async fn wait_for_wall_clock(at: Duration) -> std::io::Result<()> {
    use std::io::{Error, ErrorKind};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    use tokio::io::unix::AsyncFd;
    use tokio::io::Interest;

    // SAFETY: a new descriptor of our own, or -1.
    let raw = unsafe {
        libc::timerfd_create(libc::CLOCK_REALTIME, libc::TFD_NONBLOCK | libc::TFD_CLOEXEC)
    };
    if raw < 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: `raw` is open and owned by nobody else.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    let spec = libc::itimerspec {
        it_interval: libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        },
        it_value: libc::timespec {
            tv_sec: libc::time_t::try_from(at.as_secs()).unwrap_or(libc::time_t::MAX),
            tv_nsec: libc::c_long::from(at.subsec_nanos() as i32),
        },
    };
    // SAFETY: `spec` lives through the call; the old value is not asked for.
    let armed = unsafe {
        libc::timerfd_settime(
            fd.as_raw_fd(),
            libc::TFD_TIMER_ABSTIME | libc::TFD_TIMER_CANCEL_ON_SET,
            &spec,
            std::ptr::null_mut(),
        )
    };
    if armed < 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: the descriptor is a timer of ours, open until `ready` is dropped, closed by nobody else.
    let ready = unsafe { AsyncFd::register_with_interest(fd, Interest::READABLE)? };
    loop {
        let mut guard = ready.readable().await?;
        let read = guard.try_io(|inner| {
            let mut count = [0u8; 8];
            // SAFETY: the buffer is eight bytes, as a timer's read wants.
            let n =
                unsafe { libc::read(inner.as_raw_fd(), count.as_mut_ptr().cast(), count.len()) };
            match n {
                n if n < 0 => Err(Error::last_os_error()),
                _ => Ok(()),
            }
        });
        match read {
            Ok(Ok(())) => return Ok(()),
            // The clock was set: the caller looks at it again.
            Ok(Err(e)) if e.raw_os_error() == Some(libc::ECANCELED) => return Ok(()),
            Ok(Err(e)) if e.kind() == ErrorKind::WouldBlock => {}
            Ok(Err(e)) => return Err(e),
            Err(_would_block) => {}
        }
    }
}

#[cfg(not(target_os = "linux"))]
async fn wait_for_wall_clock(at: Duration) -> std::io::Result<()> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    tokio::time::sleep(at.saturating_sub(now).min(SPAN)).await;
    Ok(())
}

#[cfg(test)]
#[path = "clock.test.rs"]
mod tests;
