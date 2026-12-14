//! The station domain (D-station): one small stream per site, keyed by a
//! plain site id, recording the attachment of the site's one station and its
//! credential. Which process is the one is decided by an OS lock the station
//! holds on a file in the site's filesystem (R-station-flock), not here: this
//! stream has no epoch, no ttl and no lapse. The credential is in the shape of a
//! run's: a bootstrap digest spent once by the attach, and an attach key's
//! digest once per attach.
//!
//! Rule 5: nothing here reads a projection; a site's kind and parent are
//! payload on `StationAttached`, for the `station-index`.

#[allow(dead_code)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.station.v1.domain.rs"));
}
mod aggregate;
mod name;
mod refusal;
mod rejection;
mod state;

/// The station aggregate's commands, one variant per command type.
pub type StationCommand = StationStateCommand;
/// The station aggregate's events, one variant per event type.
pub type StationEvent = StationStateEvent;

pub use aggregate::StationAggregate;
pub use generated::*;
pub use name::{attach_key, bootstrap_key, host_site, station_name, station_root};
pub use refusal::NotOurs;
#[cfg(any(test, feature = "test-support"))]
pub use rejection::diagnostic_samples;
pub use rejection::{StationRejection, EN_US};
pub use state::{apply, Station, DIGEST_LEN, STATION_DOMAIN};

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
