//! The scheduler's delivery policy: an `AlarmFired` on a scheduler stream becomes the
//! target's own fact, `Record<Consumer>AlarmReached`, which the target re-checks against its
//! own arming. A consumer hears the alarms of its domain whose id it armed (the id's prefix). That is the proto's truth, and no narrower than before: each
//! consumer's handler already ignored an alarm that was not its own (a run's
//! `an_alarm_that_is_not_the_asks_due_one_records_nothing`), so an alarm of another kind
//! reaching it recorded nothing either way.
//!
//! Nothing here reads a stream: the firing names its target (domain, root) and the alarm, so
//! a firing aimed at another domain, or an alarm of another kind, is delivered to none of
//! these, and a root that is no UUID delivers nothing instead of failing.

use angzarr_embedded::markup::Outputs;
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::Timestamp;
use runs::{RecordAskAlarmReached, RunRoot, ASK_EXPIRY_ALARM_PREFIX, RUN_DOMAIN};
use scheduler::AlarmFired;

use crate::domain::{
    AggregateRoot, Bug, PolicyContext, SchedulerRunsAskDeliveryPolicy,
    SchedulerRunsAskDeliveryPolicySends,
};

/// The target's root and the alarm `fired` owes the consumer of `domain` for the alarms
/// `ours` picks; none for another domain's firing, another consumer's alarm, or a target whose
/// root is no UUID.
fn delivered(
    fired: &AlarmFired,
    domain: &str,
    ours: impl Fn(&str) -> bool,
) -> Option<(Uuid, String, Timestamp)> {
    let root = <[u8; 16]>::try_from(fired.target.root.as_slice()).ok()?;
    (fired.target.domain == domain && ours(&fired.alarm_id))
        .then(|| (Uuid::from_bytes(root), fired.alarm_id.clone(), fired.at))
}

/// `AlarmFired` for an ask's expiry alarm → `RecordAskAlarmReached` on its run.
#[derive(Clone, Debug, Default)]
pub struct RunsAskDelivery;

impl SchedulerRunsAskDeliveryPolicy for RunsAskDelivery {
    fn alarm_fired(
        &self,
        fired: &AlarmFired,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<SchedulerRunsAskDeliveryPolicySends>, Bug> {
        let ours = |id: &str| id.starts_with(ASK_EXPIRY_ALARM_PREFIX);
        Ok(match delivered(fired, RUN_DOMAIN, ours) {
            Some((root, alarm_id, at)) => {
                Outputs::new().send_to(RunRoot::of(root), RecordAskAlarmReached { alarm_id, at })
            }
            None => Outputs::new(),
        })
    }
}

#[cfg(test)]
#[path = "delivery.test.rs"]
mod tests;
