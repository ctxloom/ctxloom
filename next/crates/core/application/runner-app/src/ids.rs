//! The one place that makes a stream's root from a name: the seat's shared function (`seat-rules`), so that the daemon, the
//! runner and every test make the same root from the same name. A run's id (`NAME.N`) is made by the seat and arrives in the
//! daemon's order or on the command line: the runner never makes one.

use angzarr_embedded::v1::Uuid;
use run::domain::RunRoot;
use seat_ports::{RunId, SeatName};

/// The root of the seat's stream, in the daemon's store.
pub fn seat_root(seat: &SeatName) -> Uuid {
    Uuid::from_bytes(seat_rules::seat_root(seat.as_str()))
}

/// The root of the run's stream, in the run's own store.
pub fn run_uuid(run: &RunId) -> Uuid {
    Uuid::from_bytes(seat_rules::run_root(run.as_str()))
}

pub fn run_root(run: &RunId) -> RunRoot {
    use angzarr_embedded::markup::AggregateRoot as _;
    RunRoot::of(run_uuid(run))
}

/// The id of a command or fact of a run, made by the process: the same what and run, the same id, so that a repeat after a crash
/// decides once.
pub fn command_id(run: &RunId, what: &str) -> Uuid {
    Uuid::from_bytes(
        *uuid::Uuid::new_v5(
            &uuid::Uuid::NAMESPACE_OID,
            format!("{run}/{what}").as_bytes(),
        )
        .as_bytes(),
    )
}
