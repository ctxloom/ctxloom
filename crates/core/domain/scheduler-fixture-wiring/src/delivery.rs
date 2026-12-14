//! The scheduler's delivery policy for the test-only dummy: an `AlarmFired` for the dummy's
//! deadline alarm becomes the dummy's own `RecordDeadlineAlarmReached`, which it re-checks
//! against its own deadline.
//!
//! Nothing here reads a stream: the firing names its target (domain, root) and the alarm, so
//! a firing aimed at another domain, or an alarm of another id, is delivered to none, and a
//! root that is no UUID delivers nothing instead of failing.

use angzarr_embedded::markup::Outputs;
use angzarr_embedded::v1::Uuid;
use scheduler::AlarmFired;
use scheduler_fixture::{DummyRoot, RecordDeadlineAlarmReached, DEADLINE_ALARM, DUMMY_DOMAIN};

use crate::domain::{
    AggregateRoot, Bug, PolicyContext, SchedulerDummyDeliveryPolicy,
    SchedulerDummyDeliveryPolicySends,
};

/// `AlarmFired` for the test-only dummy's deadline → `RecordDeadlineAlarmReached`.
#[derive(Clone, Debug, Default)]
pub struct DummyDelivery;

impl SchedulerDummyDeliveryPolicy for DummyDelivery {
    fn alarm_fired(
        &self,
        fired: &AlarmFired,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<SchedulerDummyDeliveryPolicySends>, Bug> {
        let ours = fired.target.domain == DUMMY_DOMAIN && fired.alarm_id == DEADLINE_ALARM;
        let root = <[u8; 16]>::try_from(fired.target.root.as_slice()).ok();
        Ok(match root.filter(|_| ours) {
            Some(root) => Outputs::new().send_to(
                DummyRoot::of(Uuid::from_bytes(root)),
                RecordDeadlineAlarmReached {
                    alarm_id: fired.alarm_id.clone(),
                    at: fired.at,
                },
            ),
            None => Outputs::new(),
        })
    }
}

#[cfg(test)]
#[path = "delivery.test.rs"]
mod tests;
