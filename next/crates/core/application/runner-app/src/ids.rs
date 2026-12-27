//! The one place that makes a stream's root from a name.
//!
//! [inferred] The seat's own function will replace these (the coordinator's note of 2026-12-26: a run's id is `NAME.N`, made by
//! the seat, and one shared function gives the id and the root). Until it is there the roots are the version 5 UUIDs of the
//! name, as the seat's alarms test makes the seat's.

use angzarr_embedded::v1::Uuid;
use run::domain::RunRoot;
use seat_ports::{RunId, SeatName};

fn of(name: &str) -> Uuid {
    Uuid::from_bytes(*uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, name.as_bytes()).as_bytes())
}

/// The root of the seat's stream, in the daemon's store.
pub fn seat_root(seat: &SeatName) -> Uuid {
    of(seat.as_str())
}

/// The root of the run's stream, in the run's own store.
pub fn run_uuid(run: &RunId) -> Uuid {
    of(run.as_str())
}

pub fn run_root(run: &RunId) -> RunRoot {
    use angzarr_embedded::markup::AggregateRoot as _;
    RunRoot::of(run_uuid(run))
}

/// The id of a command or fact of a run, made by the process: the same what and run, the same id, so that a repeat after a crash
/// decides once.
pub fn command_id(run: &RunId, what: &str) -> Uuid {
    of(&format!("{run}/{what}"))
}
