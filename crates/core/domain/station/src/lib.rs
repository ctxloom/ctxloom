//! The station domain (D-station): one small stream per site, keyed by a
//! plain site id, deciding ONE thing: which station process holds the site's
//! attachment. The attachment is epoch-fenced (the epoch rises by one on each
//! attach, and a call at another epoch is refused at the gate), lapses like a
//! run's lease (the daemon's watch records `RecordLapse` for a holder
//! silent past its ttl; renewals are never recorded), and carries its
//! credential in the shape of a run's: a bootstrap digest spent once by the
//! attach, and an attach key's digest once per epoch.
//!
//! Rule 5: nothing here reads a projection. That a holder is silent is
//! EVIDENCE on the attach (`holder_silent`) or a recorded lapse; a site's
//! kind and parent are payload on `StationAttached`, for the `station-index`.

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
pub use name::{bootstrap_key, host_site, station_name, station_root, takeover_key};
pub use refusal::NotOurs;
#[cfg(any(test, feature = "test-support"))]
pub use rejection::diagnostic_samples;
pub use rejection::{StationRejection, EN_US};
pub use state::{after, apply, Station, DIGEST_LEN, STATION_DOMAIN};

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
