//! A run's lease through the scheduler (P5, pattern 3 of the messages-only
//! design): the holder of a run (its launcher, then its runner) records that
//! it is alive as facts and the scheduler's alarm is what ends a run whose
//! holder stopped saying so.
//!
//! - [`Lease`], the folded claim: its holder, its time and the instant it
//!   runs out (the instant its last take, renewal or grace was recorded plus
//!   its time).
//! - [`ArmsLeaseExpiry`], the runs' policy towards the scheduler: a take, a
//!   renewal or a grace arms (moves) `run-lease:<run>` ([`lease_alarm`], the
//!   run's stream root) at that instant plus the lease's time; a release, or
//!   the run's end, cancels it. Re-arming moves the alarm, so the instant an
//!   earlier take armed is never reached.
//! - [`DeliverToRuns`], the scheduler's delivery policy for the runs
//!   (`scheduler::delivery!`): it hands the run `RecordAlarmReached`, which
//!   the aggregate re-checks against its own lease (still live, its own
//!   alarm, the instant it armed) before it ends the run for runner loss, or
//!   orphaned when no runner was started ([`LEASE_EXPIRED`] is the end's
//!   detail). A lease a daemon holds ([`DAEMON_HOLDERS`]) is never ended by
//!   its alarm. Nothing probes a lock, a process or a file.

use std::convert::Infallible;

use angzarr_embedded::markup::{Commands, PolicyContext};
use angzarr_embedded::Timestamp;
use angzarr_embedded_macros::{on_event, policy};
use scheduler::{stream_for, ArmAlarm, CancelAlarm, SchedulerAggregate, Stream};

use crate::{LeaseGraced, LeaseReleased, LeaseRenewed, LeaseTaken, RunAggregate, RunEnded};

/// What a lease alarm's id begins with.
pub const LEASE_ALARM_PREFIX: &str = "run-lease:";

/// What the holder of a lease a daemon holds is named with (`daemon:<pid>`).
pub const DAEMON_HOLDERS: &str = "daemon:";

/// What a turn still open when its run's lease lapsed is failed with.
pub const LOST_TURN: &str = "its host was lost while the turn was in flight";

/// The detail of the `RunEnded` a lapsed lease records.
pub const LEASE_EXPIRED: &str = "lease expired";

/// The folded lease of a run: none until one was taken, none after it was
/// released.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lease {
    /// Who holds it, as the holder named itself.
    pub holder: String,
    /// How long it lasts from each take, renewal or grace.
    pub ttl_seconds: u32,
    /// The instant it runs out, if the page that set it was recorded.
    pub expires: Option<Timestamp>,
}

/// The lease alarm of the run whose stream's root is `root`:
/// `run-lease:<the root as a UUID's text>`.
pub fn lease_alarm(root: &[u8]) -> String {
    let uid = uuid::Uuid::from_slice(root)
        .map(|id| id.hyphenated().to_string())
        .unwrap_or_default();
    format!("{LEASE_ALARM_PREFIX}{uid}")
}

/// When a lease recorded at `recorded` for `ttl_seconds` runs out.
pub fn lease_expires(recorded: Timestamp, ttl_seconds: u32) -> Timestamp {
    Timestamp {
        seconds: recorded.seconds + i64::from(ttl_seconds),
        nanos: recorded.nanos,
    }
}

/// The runs' policy towards the scheduler: a lease arms its expiry, its
/// release cancels it.
pub struct ArmsLeaseExpiry;

/// The scheduler stream of the run the policy's trigger is on, the run's
/// stream as the alarm's target, and its alarm's id.
fn scheduler_of(ctx: &PolicyContext) -> (angzarr_embedded::v1::Uuid, Stream, String) {
    let trigger = ctx.trigger().stream.clone().unwrap_or_default();
    let root = ctx.source_root().value.to_vec();
    let alarm = lease_alarm(&root);
    let target = Stream {
        domain: trigger.domain,
        root,
        edition: trigger.edition,
    };
    (stream_for(&target), target, alarm)
}

/// The arm of the trigger's run's expiry at `ttl_seconds` from its recording.
fn armed(ctx: &PolicyContext, ttl_seconds: u32) -> Commands<SchedulerAggregate> {
    let (root, target, alarm_id) = scheduler_of(ctx);
    Commands::none().to(
        root,
        ArmAlarm {
            target,
            alarm_id,
            at: lease_expires(ctx.recorded_at(), ttl_seconds),
        },
    )
}

/// The cancel of the trigger's run's expiry.
fn cancelled(ctx: &PolicyContext) -> Commands<SchedulerAggregate> {
    let (root, _, alarm_id) = scheduler_of(ctx);
    Commands::none().to(root, CancelAlarm { alarm_id })
}

#[policy(name = "runs-arm-lease-expiry", source = RunAggregate, target = SchedulerAggregate)]
impl ArmsLeaseExpiry {
    #[on_event(LeaseTaken)]
    fn taken(
        &self,
        event: &LeaseTaken,
        ctx: &PolicyContext,
    ) -> Result<Commands<SchedulerAggregate>, Infallible> {
        Ok(armed(ctx, event.ttl_seconds))
    }

    #[on_event(LeaseRenewed)]
    fn renewed(
        &self,
        event: &LeaseRenewed,
        ctx: &PolicyContext,
    ) -> Result<Commands<SchedulerAggregate>, Infallible> {
        Ok(armed(ctx, event.ttl_seconds))
    }

    #[on_event(LeaseGraced)]
    fn graced(
        &self,
        event: &LeaseGraced,
        ctx: &PolicyContext,
    ) -> Result<Commands<SchedulerAggregate>, Infallible> {
        Ok(armed(ctx, event.ttl_seconds))
    }

    #[on_event(LeaseReleased)]
    fn released(
        &self,
        event: &LeaseReleased,
        ctx: &PolicyContext,
    ) -> Result<Commands<SchedulerAggregate>, Infallible> {
        let _ = event;
        Ok(cancelled(ctx))
    }

    #[on_event(RunEnded)]
    fn ended(
        &self,
        event: &RunEnded,
        ctx: &PolicyContext,
    ) -> Result<Commands<SchedulerAggregate>, Infallible> {
        let _ = event;
        Ok(cancelled(ctx))
    }
}

scheduler::delivery!(DeliverToRuns, RunAggregate);

#[cfg(test)]
#[path = "lease.test.rs"]
mod tests;
