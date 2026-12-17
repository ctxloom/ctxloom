//! The scheduler's ports.
//!
//! - [`Clock`]: the instant, UTC. The production adapter reads the system
//!   clock; the core reads none.
//! - [`Wait`]: the loop's pause between ticks. The loop waits through it so a
//!   test's wait returns at once; it draws no jitter, so it is not the
//!   kernel's `Time`.
//!
//! The fakes ([`FakeClock`], [`RecordingWait`]) are behind `test-support`.

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use angzarr_embedded::Timestamp;

/// The loop's pause: a future that completes once `backoff` has passed, or
/// sooner where the adapter says the loop should look again.
pub trait Wait: Send + Sync {
    fn wait(&self, backoff: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
}

/// The instant now, UTC.
pub trait Clock: Send + Sync {
    fn now(&self) -> Timestamp;
}

#[cfg(any(test, feature = "test-support"))]
mod fakes;
#[cfg(any(test, feature = "test-support"))]
pub use fakes::{FakeClock, RecordingWait};

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
