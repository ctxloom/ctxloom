//! `OpenThread` on the calling thread's id, read with `GetThreadTimes`.

use std::io;
use std::time::Duration;

use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE};
use windows_sys::Win32::System::Threading::{
    GetCurrentThreadId, GetThreadTimes, OpenThread, THREAD_QUERY_LIMITED_INFORMATION,
};

use crate::ThreadCpu;

/// A real handle (the pseudo-handle `GetCurrentThread` returns names
/// whichever thread uses it), closed with the reader.
struct Handle(HANDLE);

// SAFETY: a thread handle is usable from any thread.
unsafe impl Send for Handle {}
// SAFETY: reading times through it is thread-safe.
unsafe impl Sync for Handle {}

pub(super) fn this_thread_cpu() -> io::Result<Box<dyn ThreadCpu>> {
    // SAFETY: plain calls; a null handle is the failure.
    let handle = unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, 0, GetCurrentThreadId()) };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    Ok(Box::new(Handle(handle)))
}

/// A FILETIME span: 100 ns units.
fn span(t: FILETIME) -> Duration {
    let ticks = (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Duration::from_nanos(ticks.saturating_mul(100))
}

impl ThreadCpu for Handle {
    fn cpu_time(&self) -> io::Result<Duration> {
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: the handle is open for the reader's life; the out-pointers
        // are valid.
        let ok =
            unsafe { GetThreadTimes(self.0, &mut created, &mut exited, &mut kernel, &mut user) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(span(kernel) + span(user))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: closes the handle `OpenThread` made, once.
        unsafe {
            CloseHandle(self.0);
        }
    }
}
