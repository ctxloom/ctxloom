//! A titler launch handed carries an alarm: `OneShotHanded` arms
//! `title-handed:<session>:<attempt>:<retitle>` at its recording plus
//! [`TITLE_HANDED_SECONDS`]; the run enqueued for that attempt cancels it, and an alarm that
//! fires first records the attempt as a failed one (`RecordTitleFailed`, retryable,
//! [`TITLE_LAUNCH_LOST`]): the launch was handed and no run was ever enqueued, because the
//! daemon that handed it is gone. The alarm is a commit on the scheduler's stream, so it
//! survives that daemon. These are the ids and the instants; the policies that arm, cancel
//! and deliver are the wiring crate's.

use angzarr_embedded::Timestamp;

/// What a title-handed alarm's id begins with.
pub const TITLE_HANDED_ALARM_PREFIX: &str = "title-handed:";

/// How long a handed titler launch waits for its run to be enqueued: the launch enqueues at
/// once, so this is the time a daemon is given to die in, and the alarm's time passing means
/// it did.
pub const TITLE_HANDED_SECONDS: i64 = 60;

/// The reason of a failed titler attempt handed and never launched.
pub const TITLE_LAUNCH_LOST: &str = "title-launch-lost";

/// The alarm of the titler attempt `attempt` of `retitle` for the session whose stream's root
/// is `root`: `title-handed:<root as a UUID>:<attempt>:<retitle>`. The retitle id is last, so
/// whatever it holds is read back whole.
pub fn title_handed_alarm(root: &[u8], retitle: &str, attempt: u32) -> String {
    let uid = uuid::Uuid::from_slice(root)
        .map(|id| id.hyphenated().to_string())
        .unwrap_or_default();
    format!("{TITLE_HANDED_ALARM_PREFIX}{uid}:{attempt}:{retitle}")
}

/// When the launch handed at `handed_at` is counted lost.
pub fn title_handed_at(handed_at: Timestamp) -> Timestamp {
    Timestamp {
        seconds: handed_at.seconds + TITLE_HANDED_SECONDS,
        nanos: handed_at.nanos,
    }
}

/// The retitle id and the attempt a title-handed alarm of any session is for; none for any
/// other alarm.
pub fn title_handed_attempt(alarm_id: &str) -> Option<(String, u32)> {
    let rest = alarm_id.strip_prefix(TITLE_HANDED_ALARM_PREFIX)?;
    let (_session, rest) = rest.split_once(':')?;
    let (attempt, retitle) = rest.split_once(':')?;
    Some((retitle.to_string(), attempt.parse().ok()?))
}

#[cfg(test)]
#[path = "title_handed.test.rs"]
mod tests;
