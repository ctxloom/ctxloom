//! A site's station process, as a state machine over ports (S9). It attaches
//! through the daemon's [`Link`] once it holds the site's [`SiteLock`] (an OS
//! lock the kernel frees when its holder dies: the one thing that says which
//! process is the site's station), exits idle when nothing has used it for a bound, and releases its
//! attachment on a clean exit. It never gives up the role on silence. Time,
//! the lock, the link and "is anyone using me" are
//! ports, so every exit is forced by a test that moves a clock and sleeps for
//! none.
//!
//! What the gate's holder admission (S7) owns plugs in at one seam, named here with the stub that
//! stands until then:
//! - [`Link`]: the daemon-credentialed calls over the shared pinned TLS, credentialed as every
//!   other client is (R-station-tls); the stub is [`UnadmittedLink`], which refuses every attach.
//!
//! The station serves nothing on a transport of its own yet: the hook service (S20) comes over
//! that same TLS. The process shell (the hidden `ctxloom station-process` verb, its site lock, its
//! clock and signals) is an adapter over these ports and lives beside the other process verbs.

mod error;
mod station;

#[cfg(any(test, feature = "test-support"))]
pub use error::diagnostic_samples;
pub use error::{StationError, EN_US};
pub use station::{Clock, Config, Exit, Link, SiteLock, Station, UnadmittedLink, Usage};

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
