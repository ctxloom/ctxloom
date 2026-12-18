//! The owed incarnation's lease: an incarnation owed arms
//! `owed-lease:<session>:<incarnation>` at its recording plus
//! [`OWED_LEASE_SECONDS`]; the run's lease taken for that incarnation
//! cancels it, and an alarm that fires first asks the session to lapse the
//! incarnation (`LapseOwedLease`): it ends `orphaned` (no runner claimed it)
//! unless the session has seen its run enqueued, which only the run's own end
//! ends. The alarm is a commit on the scheduler's stream,
//! so a lapse survives the daemon that armed it. These are the ids and the
//! instants; the policies that arm, cancel and deliver are the wiring
//! crate's.

use angzarr_embedded::Timestamp;

/// What an owed-lease alarm's id begins with.
pub const OWED_LEASE_ALARM_PREFIX: &str = "owed-lease:";

/// How long an owed incarnation waits for a runner to take its run's lease:
/// the run lease's own length (`run_ports::LEASE_SECONDS`).
pub const OWED_LEASE_SECONDS: i64 = 60;

/// The alarm of the session whose stream's root is `root`, for `incarnation`:
/// `owed-lease:<root as a UUID>:<incarnation>`.
pub fn owed_lease_alarm(root: &[u8], incarnation: u32) -> String {
    let uid = uuid::Uuid::from_slice(root)
        .map(|id| id.hyphenated().to_string())
        .unwrap_or_default();
    format!("{OWED_LEASE_ALARM_PREFIX}{uid}:{incarnation}")
}

/// When the incarnation owed at `owed_at` lapses unclaimed.
pub fn owed_lease_at(owed_at: Timestamp) -> Timestamp {
    Timestamp {
        seconds: owed_at.seconds + OWED_LEASE_SECONDS,
        nanos: owed_at.nanos,
    }
}

/// The incarnation an owed-lease alarm of any session is for; none for any
/// other alarm.
pub fn owed_lease_incarnation(alarm_id: &str) -> Option<u32> {
    let (_, incarnation) = alarm_id
        .strip_prefix(OWED_LEASE_ALARM_PREFIX)?
        .rsplit_once(':')?;
    incarnation.parse().ok()
}

#[cfg(test)]
#[path = "owed.test.rs"]
mod tests;
