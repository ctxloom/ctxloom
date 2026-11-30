//! The runs domain. A run is one runner incarnation of a session: its stream's
//! root is UUIDv5(session, incarnation) (plan 3.3, D5 Q4), so a session's
//! second incarnation is a new stream and a late fact for an ended run can
//! never touch the resumed one. ONE run per incarnation, NOT per turn.

// The generated command enum: `EnqueueRun` carries the run's evidence and its
// lock (rulings 73e, 92), the other commands little, so its variants differ in
// size; a command is built once per run, so the size costs nothing. The event
// enum's conversions grow a line per event (as the sessions domain's do).
#[allow(dead_code, clippy::large_enum_variant, clippy::too_many_lines)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.runs.v1.domain.rs"));
}
mod aggregate;
mod lease;
mod refusal;
mod rejection;
mod state;
mod turns;

/// The run aggregate's commands, one variant per command type.
pub type RunCommand = RunStateCommand;
/// The run aggregate's events, one variant per event type.
pub type RunEvent = RunStateEvent;

pub use aggregate::{pre_launch_refusal, RunAggregate};
pub use generated::*;
pub use lease::{
    lease_alarm, lease_expires, ArmsLeaseExpiry, DeliverToRuns, Lease, DAEMON_HOLDERS,
    LEASE_ALARM_PREFIX, LEASE_EXPIRED, LOST_TURN,
};
pub use refusal::NotOurs;
#[cfg(any(test, feature = "test-support"))]
pub use rejection::diagnostic_samples;
pub use rejection::{LaunchFinding, RunRejection, EN_US};
pub use state::{apply, OpenTurn, RunState, RUN_DOMAIN};

/// The root of the run stream for `session`'s `incarnation`: UUIDv5 of the
/// incarnation's decimal text in the session's own UUID namespace. FIXED once
/// chosen: run ids are derived from it. A session that is not UUID text has
/// the namespace of its own text, so the root is still a pure function of both.
pub fn run_root(session: &str, incarnation: u32) -> angzarr_embedded::v1::Uuid {
    let namespace = uuid::Uuid::parse_str(session)
        .unwrap_or_else(|_| uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, session.as_bytes()));
    let root = uuid::Uuid::new_v5(&namespace, incarnation.to_string().as_bytes());
    angzarr_embedded::v1::Uuid::from_bytes(*root.as_bytes())
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
