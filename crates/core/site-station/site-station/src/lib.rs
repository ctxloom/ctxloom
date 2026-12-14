//! A site's station process, as a state machine over ports (S9). It attaches
//! through the daemon's [`Link`] once it holds the site's [`SiteLock`] (an OS
//! lock the kernel frees when its holder dies: the one thing that says which
//! process is the site's station), publishes its loopback endpoint once
//! attached, exits idle when nothing has used it for a bound, and releases its
//! attachment on a clean exit. It never gives up the role on silence. Time,
//! the lock, the link, the endpoint's file and "is anyone using me" are
//! ports, so every exit is forced by a test that moves a clock and sleeps for
//! none.
//!
//! What the gate's holder admission (S7) owns plugs in at two seams, each
//! named here with the stub that stands until then:
//! - [`Link`]: the daemon-credentialed calls (the holder bearer
//!   `<kind>.<root>.<token>` and the exchange of the bootstrap); the stub is
//!   [`UnadmittedLink`], which refuses every attach.
//! - [`Admission`]: whether a client of the loopback endpoint is admitted,
//!   and as which class of token (the challenge handshake of D-tls-scope:
//!   loopback, a token, no TLS); the stub is [`RefusesEveryone`].
//!
//! The process shell (the loopback listener, the endpoint file, the hidden
//! `ctxloom station-process` verb) is an adapter over these ports and lives beside the
//! other process verbs.

mod admission;
mod endpoint;
mod error;
mod station;

pub use admission::{Admission, Class, Denied, RefusesEveryone};
pub use endpoint::{EndpointFile, EndpointRecord};
#[cfg(any(test, feature = "test-support"))]
pub use error::diagnostic_samples;
pub use error::{StationError, EN_US};
pub use station::{Clock, Config, Exit, Link, SiteLock, Station, UnadmittedLink, Usage};

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
