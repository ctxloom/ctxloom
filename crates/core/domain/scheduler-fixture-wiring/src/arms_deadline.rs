//! The test-only dummy's policy towards the scheduler: a deadline set arms the alarm, a close
//! cancels it.

use angzarr_embedded::markup::{Outputs, Refused};
use scheduler::{stream_for, ArmAlarm, CancelAlarm, SchedulerRoot, Stream};
use scheduler_fixture::{DeadlineSet, DummyClosed, DEADLINE_ALARM};

use crate::bugs::REFUSAL_UNANSWERED;
use crate::domain::{
    AggregateRoot, ArmsDeadlinePolicy, ArmsDeadlinePolicyCommand, ArmsDeadlinePolicyRefusal,
    ArmsDeadlinePolicyRefusalSends, ArmsDeadlinePolicySends, Bug, PolicyContext,
};

/// `DeadlineSet` and `DummyClosed` on a dummy → its alarm armed and cancelled.
#[derive(Clone, Debug, Default)]
pub struct ArmsDeadline;

/// The scheduler stream's root and the target the dummy's events are for.
fn scheduler_of(ctx: &PolicyContext) -> (SchedulerRoot, Stream) {
    let trigger = ctx.trigger().stream.clone().unwrap_or_default();
    let target = Stream {
        domain: trigger.aggregate,
        root: ctx.source_root().value.to_vec(),
        edition: trigger.edition,
    };
    (SchedulerRoot::of(stream_for(&target)), target)
}

impl ArmsDeadlinePolicy for ArmsDeadline {
    fn deadline_set(
        &self,
        event: &DeadlineSet,
        ctx: &PolicyContext,
    ) -> Result<Outputs<ArmsDeadlinePolicySends>, Bug> {
        let (root, target) = scheduler_of(ctx);
        Ok(Outputs::new().send_to(
            root,
            ArmAlarm {
                target,
                alarm_id: DEADLINE_ALARM.to_string(),
                at: event.deadline,
            },
        ))
    }

    fn dummy_closed(
        &self,
        _event: &DummyClosed,
        ctx: &PolicyContext,
    ) -> Result<Outputs<ArmsDeadlinePolicySends>, Bug> {
        let (root, _) = scheduler_of(ctx);
        Ok(Outputs::new().send_to(
            root,
            CancelAlarm {
                alarm_id: DEADLINE_ALARM.to_string(),
            },
        ))
    }

    fn refused(
        &self,
        _command: ArmsDeadlinePolicyCommand,
        refusal: ArmsDeadlinePolicyRefusal,
        _ctx: &Refused,
    ) -> Result<Outputs<ArmsDeadlinePolicyRefusalSends>, Bug> {
        let refusal = match refusal {
            ArmsDeadlinePolicyRefusal::AlarmIdEmpty(_) => "AlarmIdEmpty",
            ArmsDeadlinePolicyRefusal::TargetMismatch(_) => "TargetMismatch",
        };
        Err(Bug::new(REFUSAL_UNANSWERED)
            .arg("command", "ArmAlarm")
            .arg("refusal", refusal))
    }
}

#[cfg(test)]
#[path = "arms_deadline.test.rs"]
mod tests;
