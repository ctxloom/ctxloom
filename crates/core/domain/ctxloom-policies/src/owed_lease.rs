//! The owed incarnation's lease, as the policies carry it to the scheduler
//! and back: an incarnation owed arms `sessions::owed_lease_alarm` on its
//! session's scheduler stream; the lease of the run for that incarnation
//! taken cancels it; an alarm that fires first asks the session to lapse the incarnation,
//! which the session decides against its own state: it ends it `orphaned` unless it has seen
//! the incarnation's run enqueued, which only the run's own end ends (`LapseOwedLease`).
//!
//! Nothing here reads a stream: the owed event and the lease event each name
//! the session and the incarnation, and the firing names its target.

use angzarr_embedded::markup::{Outputs, Refused};
use angzarr_embedded::v1::Uuid;
use runs::LeaseTaken;
use scheduler::{stream_for, AlarmFired, ArmAlarm, CancelAlarm, SchedulerRoot, Stream};
use sessions::{
    owed_lease_alarm, owed_lease_at, owed_lease_incarnation, IncarnationOwed, LapseOwedLease,
    SessionRoot, SESSION_DOMAIN,
};

use crate::bugs::REFUSAL_UNANSWERED;
use crate::domain::{
    AggregateRoot, Bug, OwedLeasePolicy, OwedLeasePolicyCommand, OwedLeasePolicyRefusal,
    OwedLeasePolicyRefusalSends, OwedLeasePolicySends, PolicyContext,
    SchedulerSessionsOwedDeliveryPolicy, SchedulerSessionsOwedDeliveryPolicyCommand,
    SchedulerSessionsOwedDeliveryPolicyRefusal, SchedulerSessionsOwedDeliveryPolicyRefusalSends,
    SchedulerSessionsOwedDeliveryPolicySends,
};

/// The scheduler stream of the session whose stream is `root` in `edition`, and the target
/// an alarm on it is armed for.
fn scheduler_of(root: &[u8], edition: Option<String>) -> (SchedulerRoot, Stream) {
    let target = Stream {
        domain: SESSION_DOMAIN.to_string(),
        root: root.to_vec(),
        edition,
    };
    (SchedulerRoot::of(stream_for(&target)), target)
}

/// An incarnation owed → its lease's alarm armed; the run's lease taken for it → the alarm
/// cancelled.
#[derive(Clone, Debug, Default)]
pub struct OwedLease;

impl OwedLeasePolicy for OwedLease {
    fn incarnation_owed(
        &self,
        owed: &IncarnationOwed,
        ctx: &PolicyContext,
    ) -> Result<Outputs<OwedLeasePolicySends>, Bug> {
        let root = ctx.source_root().value.to_vec();
        let edition = ctx.trigger().stream.clone().unwrap_or_default().edition;
        let (scheduler, target) = scheduler_of(&root, edition);
        Ok(Outputs::new().send_to(
            scheduler,
            ArmAlarm {
                target,
                alarm_id: owed_lease_alarm(&root, owed.incarnation),
                at: owed_lease_at(ctx.recorded_at()),
            },
        ))
    }

    fn lease_taken(
        &self,
        taken: &LeaseTaken,
        ctx: &PolicyContext,
    ) -> Result<Outputs<OwedLeasePolicySends>, Bug> {
        // A run enqueued with no session (a legacy record) claims nothing.
        let Ok(session) = uuid::Uuid::parse_str(&taken.session) else {
            return Ok(Outputs::new());
        };
        let edition = ctx.trigger().stream.clone().unwrap_or_default().edition;
        let (scheduler, _) = scheduler_of(session.as_bytes(), edition);
        Ok(Outputs::new().send_to(
            scheduler,
            CancelAlarm {
                alarm_id: owed_lease_alarm(session.as_bytes(), taken.incarnation),
            },
        ))
    }

    /// An arming is refused only for an empty alarm id or a target another stream owns, and a
    /// cancel of an alarm never armed or already settled is recorded as nothing: none can come
    /// of an incarnation the session recorded.
    fn refused(
        &self,
        _command: OwedLeasePolicyCommand,
        refusal: OwedLeasePolicyRefusal,
        _ctx: &Refused,
    ) -> Result<Outputs<OwedLeasePolicyRefusalSends>, Bug> {
        let refusal = match refusal {
            OwedLeasePolicyRefusal::AlarmIdEmpty(_) => "AlarmIdEmpty",
            OwedLeasePolicyRefusal::TargetMismatch(_) => "TargetMismatch",
        };
        Err(Bug::new(REFUSAL_UNANSWERED)
            .arg("command", "ArmAlarm")
            .arg("refusal", refusal))
    }
}

/// `AlarmFired` for an owed lease's alarm → the session asked to lapse the incarnation it was
/// armed for. The session decides, on its own state, whether the lease lapsed unclaimed: it
/// refuses for a run it has seen enqueued, which only the run's own end ends.
#[derive(Clone, Debug, Default)]
pub struct SessionsOwedDelivery;

impl SchedulerSessionsOwedDeliveryPolicy for SessionsOwedDelivery {
    fn alarm_fired(
        &self,
        fired: &AlarmFired,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<SchedulerSessionsOwedDeliveryPolicySends>, Bug> {
        let root = <[u8; 16]>::try_from(fired.target.root.as_slice()).ok();
        let incarnation = owed_lease_incarnation(&fired.alarm_id);
        Ok(match (root, incarnation) {
            (Some(root), Some(incarnation)) if fired.target.domain == SESSION_DOMAIN => {
                Outputs::new().send_to(
                    SessionRoot::of(Uuid::from_bytes(root)),
                    LapseOwedLease { incarnation },
                )
            }
            _ => Outputs::new(),
        })
    }

    /// The session refuses a lapse for a run it has seen enqueued: the alarm raced the run's
    /// lease taken, and the run's own end ends the incarnation. The refusal is the session's
    /// coded answer; there is nothing to send for it.
    fn refused(
        &self,
        _command: SchedulerSessionsOwedDeliveryPolicyCommand,
        refusal: SchedulerSessionsOwedDeliveryPolicyRefusal,
        _ctx: &Refused,
    ) -> Result<Outputs<SchedulerSessionsOwedDeliveryPolicyRefusalSends>, Bug> {
        match refusal {
            SchedulerSessionsOwedDeliveryPolicyRefusal::OwedLeaseRunEnqueued(_) => {
                Ok(Outputs::new())
            }
        }
    }
}

#[cfg(test)]
#[path = "owed_lease.test.rs"]
mod tests;
