//! `mach_thread_self` and `thread_info(THREAD_BASIC_INFO)`.

use std::io;
use std::time::Duration;

use crate::ThreadCpu;

/// The thread's Mach port: a send right, held for as long as the reader is.
struct Port(libc::mach_port_t);

pub(super) fn this_thread_cpu() -> io::Result<Box<dyn ThreadCpu>> {
    // SAFETY: no arguments; returns a send right the `Port` releases.
    let port = unsafe { libc::mach_thread_self() };
    Ok(Box::new(Port(port)))
}

fn time(value: libc::time_value_t) -> Duration {
    Duration::new(
        u64::try_from(value.seconds).unwrap_or(0),
        u32::try_from(value.microseconds)
            .unwrap_or(0)
            .saturating_mul(1000),
    )
}

impl ThreadCpu for Port {
    fn cpu_time(&self) -> io::Result<Duration> {
        // SAFETY: zeroed is a valid thread_basic_info (plain integers).
        let mut info: libc::thread_basic_info = unsafe { std::mem::zeroed() };
        let mut count = libc::THREAD_BASIC_INFO_COUNT;
        // SAFETY: `info` and `count` are valid out-pointers sized by `count`.
        let kr = unsafe {
            libc::thread_info(
                self.0,
                libc::THREAD_BASIC_INFO as u32,
                std::ptr::addr_of_mut!(info).cast(),
                &mut count,
            )
        };
        if kr != 0 {
            return Err(io::Error::other(format!("thread_info failed: {kr}")));
        }
        Ok(time(info.user_time) + time(info.system_time))
    }
}

impl Drop for Port {
    fn drop(&mut self) {
        // SAFETY: releases the send right `mach_thread_self` made.
        unsafe {
            libc::mach_port_deallocate(libc::mach_task_self(), self.0);
        }
    }
}
