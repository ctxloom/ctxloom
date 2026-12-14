//! A titler's backoff through the scheduler: a retryable failure arms
//! `title-retry:<session>:<attempt>` at the failure's recorded time plus its
//! backoff, and the alarm reached is delivered to the session, which
//! re-checks it against its own failures and records [`crate::TitleRetryDue`],
//! the record that wakes the daemon's round. No poll loop runs for it; a
//! cap or a needs-change failure arms nothing.

use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::Timestamp;
use scheduler::{stream_for, ArmAlarm, Stream};

use crate::{TitleFailed, TitleFailureKind};

/// What a titler-retry alarm's id begins with.
pub const TITLE_RETRY_ALARM_PREFIX: &str = "title-retry:";

/// The most titler attempts one retitle id gets when its failures are
/// retryable.
pub const TITLE_RETRYABLE_ATTEMPTS: u32 = 3;

/// How long after its failure the next attempt waits, seconds, by the
/// failures so far (1 minute, 10 minutes, 1 hour); none once the attempts
/// are spent.
pub fn title_backoff_seconds(failures: u32) -> Option<i64> {
    const WAITS: [i64; 3] = [60, 600, 3600];
    if failures == 0 || failures >= TITLE_RETRYABLE_ATTEMPTS {
        return None;
    }
    WAITS.get(usize::try_from(failures - 1).ok()?).copied()
}

/// When a retryable failure number `failures`, recorded at `failed_at`, owes
/// its next attempt; none where no retry follows.
pub fn title_retry_at(failed_at: Timestamp, failures: u32) -> Option<Timestamp> {
    let wait = title_backoff_seconds(failures)?;
    Some(Timestamp {
        seconds: failed_at.seconds + wait,
        nanos: failed_at.nanos,
    })
}

/// The alarm of the session whose stream's root is `root`, for the attempt
/// that follows `failures` failures: `title-retry:<root as a UUID>:<attempt>`.
pub fn title_retry_alarm(root: &[u8], failures: u32) -> String {
    let uid = uuid::Uuid::from_slice(root)
        .map(|id| id.hyphenated().to_string())
        .unwrap_or_default();
    format!("{TITLE_RETRY_ALARM_PREFIX}{uid}:{}", failures + 1)
}

/// The sessions' policy towards the scheduler: a retryable titler failure
/// arms its retry. The decision alone; the policy's registration is the wiring
/// crate's (awaiting the R9 pattern ruling).
pub struct ArmsTitleRetry;

impl ArmsTitleRetry {
    /// The alarm `event`, a titler failure of the session whose stream is `trigger`, arms
    /// on that session's scheduler stream, recorded at `recorded_at`: the stream it is
    /// armed on and the command. None for a failure that is not retryable or whose
    /// attempts are spent.
    pub fn failed(
        &self,
        event: &TitleFailed,
        recorded_at: Timestamp,
        source_root: &[u8],
        trigger: Cover,
    ) -> Option<(Uuid, ArmAlarm)> {
        if event.kind != TitleFailureKind::Retryable {
            return None;
        }
        let at = title_retry_at(recorded_at, event.attempt)?;
        let alarm_id = title_retry_alarm(source_root, event.attempt);
        let target = Stream {
            domain: trigger.aggregate,
            root: source_root.to_vec(),
            edition: trigger.edition,
        };
        Some((
            stream_for(&target),
            ArmAlarm {
                target,
                alarm_id,
                at,
            },
        ))
    }
}

#[cfg(test)]
#[path = "retry.test.rs"]
mod tests;
