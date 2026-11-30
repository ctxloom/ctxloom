//! How a holder keeps a run's lease (P5, pattern 3 of the messages-only
//! design): the lease's time and how often its holder renews it, pure, so
//! the frontend's and the daemon's holders agree and a test sets the time.
//!
//! A lease lasts [`LEASE_SECONDS`] (60 s, renewed every 20 s) from each take, renewal and grace; its
//! holder renews [`RENEWALS_PER_LEASE`] times in that span, so two renewals
//! missed in a row (a stalled host, a daemon restarting) still leave a third
//! before it lapses. A lapse is what the scheduler's alarm turns into the
//! run's end, which the OS lock it replaces did at once (a dead process's
//! lock reads free): the cost of a lease is that a dead holder is noticed
//! within its time, not instantly.

use std::time::Duration;

/// How long a lease lasts from each take, renewal and grace, unless told
/// otherwise (test-support: `CTXLOOM_TEST_LEASE_SECONDS`).
pub const LEASE_SECONDS: u32 = 60;

/// How many times its holder renews it within its time.
pub const RENEWALS_PER_LEASE: u32 = 3;

/// How often a holder renews a lease of `ttl_seconds`: a third of it (20 s
/// of the default 60).
pub fn renew_every(ttl_seconds: u32) -> Duration {
    Duration::from_secs(u64::from(ttl_seconds)) / RENEWALS_PER_LEASE
}

/// The variable test-support builds read the lease's time from, in seconds.
pub const TEST_LEASE_VARIABLE: &str = "CTXLOOM_TEST_LEASE_SECONDS";

/// The lease's time in seconds: `told` (the variable's value, which a plain
/// build never reads) when it is a positive whole number, else
/// [`LEASE_SECONDS`].
pub fn lease_seconds(told: Option<&str>) -> u32 {
    told.and_then(|text| text.trim().parse::<u32>().ok())
        .filter(|seconds| *seconds > 0)
        .unwrap_or(LEASE_SECONDS)
}

#[cfg(test)]
#[path = "lease.test.rs"]
mod tests;
