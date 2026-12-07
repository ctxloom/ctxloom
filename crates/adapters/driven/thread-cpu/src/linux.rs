//! `pthread_getcpuclockid`, read with `clock_gettime` from any thread.

use std::io;
use std::time::Duration;

use crate::ThreadCpu;

struct Clock(libc::clockid_t);

pub(super) fn this_thread_cpu() -> io::Result<Box<dyn ThreadCpu>> {
    let mut id: libc::clockid_t = 0;
    // SAFETY: `id` is a valid out-pointer; the calling thread's handle is
    // always valid.
    let err = unsafe { libc::pthread_getcpuclockid(libc::pthread_self(), &mut id) };
    match err {
        0 => Ok(Box::new(Clock(id))),
        errno => Err(io::Error::from_raw_os_error(errno)),
    }
}

impl ThreadCpu for Clock {
    fn cpu_time(&self) -> io::Result<Duration> {
        let mut at = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: `at` is a valid out-pointer. A clock of a thread that has
        // exited fails (ESRCH) rather than reading freed memory.
        if unsafe { libc::clock_gettime(self.0, &mut at) } != 0 {
            return Err(io::Error::last_os_error());
        }
        let secs = u64::try_from(at.tv_sec).unwrap_or(0);
        let nanos = u32::try_from(at.tv_nsec).unwrap_or(0);
        Ok(Duration::new(secs, nanos))
    }
}
