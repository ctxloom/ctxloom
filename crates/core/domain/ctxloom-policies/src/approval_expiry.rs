//! The ask-expiry policy: a run's ask arms its own expiry alarm with the
//! scheduler, and its answer or withdrawal cancels it. The alarm is addressed
//! to the run (the run's own delivery, `runs::DeliverToRuns`, hands it back
//! as `RecordAlarmReached`), whose aggregate re-checks it against the ask's
//! state before it denies the ask, so a late or stale alarm records nothing.
//!
//! An ask with no time (`approval_timeout: now`) is expired in its own decide
//! and arms nothing; an expiry is the alarm's own, so nothing is left to
//! cancel. The alarm's id and instant are the run's (`runs::ask_expiry_alarm`,
//! `runs::ask_expiry_at`), the same the run folds into the ask.

use angzarr_embedded::markup::{Outputs, Refused};
use angzarr_embedded::v1::Uuid;
use runs::{ask_expiry_alarm, ask_expiry_at, RunAskSettled, RunAskSettledOutcome, RunAsked};
use scheduler::{stream_for, ArmAlarm, CancelAlarm, SchedulerRoot, Stream};

use crate::bugs::REFUSAL_UNANSWERED;
use crate::domain::{
    AggregateRoot, ArmsExpiryPolicy, ArmsExpiryPolicyCommand, ArmsExpiryPolicyRefusal,
    ArmsExpiryPolicyRefusalSends, ArmsExpiryPolicySends, Bug, PolicyContext,
};

/// A run's ask events → its expiry alarm armed and cancelled on the scheduler.
#[derive(Clone, Debug, Default)]
pub struct ArmsExpiry;

impl ArmsExpiryPolicy for ArmsExpiry {
    fn run_asked(
        &self,
        asked: &RunAsked,
        ctx: &PolicyContext,
    ) -> Result<Outputs<ArmsExpiryPolicySends>, Bug> {
        if asked.timeout_seconds == 0 {
            return Ok(Outputs::new());
        }
        let (scheduler, target) = scheduler_of(ctx);
        let root = ctx.source_root().value.to_vec();
        Ok(Outputs::new().send_to(
            scheduler,
            ArmAlarm {
                target,
                alarm_id: ask_expiry_alarm(&root, &asked.request_id),
                at: ask_expiry_at(ctx.recorded_at(), asked.timeout_seconds),
            },
        ))
    }

    /// An answer or a withdrawal cancels the alarm; an expiry is the alarm's own, so nothing is
    /// left to cancel.
    fn run_ask_settled(
        &self,
        settled: &RunAskSettled,
        ctx: &PolicyContext,
    ) -> Result<Outputs<ArmsExpiryPolicySends>, Bug> {
        Ok(match settled.outcome {
            RunAskSettledOutcome::Answered(_) | RunAskSettledOutcome::Withdrawn(_) => {
                cancelled(ctx, &settled.request_id)
            }
            RunAskSettledOutcome::Expired(_) => Outputs::new(),
        })
    }

    /// An arming is refused only for an empty alarm id or a target another stream owns: neither
    /// can come of an ask the run recorded.
    fn refused(
        &self,
        _command: ArmsExpiryPolicyCommand,
        refusal: ArmsExpiryPolicyRefusal,
        _ctx: &Refused,
    ) -> Result<Outputs<ArmsExpiryPolicyRefusalSends>, Bug> {
        let refusal = match refusal {
            ArmsExpiryPolicyRefusal::AlarmIdEmpty(_) => "AlarmIdEmpty",
            ArmsExpiryPolicyRefusal::TargetMismatch(_) => "TargetMismatch",
        };
        Err(Bug::new(REFUSAL_UNANSWERED)
            .arg("command", "ArmAlarm")
            .arg("refusal", refusal))
    }
}

/// The scheduler stream of the run the event is on, and the target it is armed for.
fn scheduler_of(ctx: &PolicyContext) -> (SchedulerRoot, Stream) {
    let trigger = ctx.trigger().stream.clone().unwrap_or_default();
    let target = Stream {
        domain: trigger.aggregate,
        root: ctx.source_root().value.to_vec(),
        edition: trigger.edition,
    };
    (SchedulerRoot::of(stream_for(&target)), target)
}

/// The cancel of the expiry of the ask `request_id` of the run the event is on.
fn cancelled(ctx: &PolicyContext, request_id: &str) -> Outputs<ArmsExpiryPolicySends> {
    let (scheduler, _) = scheduler_of(ctx);
    let root: &Uuid = ctx.source_root();
    Outputs::new().send_to(
        scheduler,
        CancelAlarm {
            alarm_id: ask_expiry_alarm(&root.value, request_id),
        },
    )
}

#[cfg(test)]
#[path = "approval_expiry.test.rs"]
mod tests;
