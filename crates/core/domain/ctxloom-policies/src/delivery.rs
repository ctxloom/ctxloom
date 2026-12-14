//! The scheduler's delivery policies: an `AlarmFired` on a scheduler stream becomes the
//! target's own fact, `Record<Consumer>AlarmReached`, which the target re-checks against its
//! own arming. One policy per consumer, because a policy has one output aggregate and each
//! consumer owns the fact it is delivered; a consumer hears the alarms of its domain whose id
//! it armed (the id's prefix).
//!
//! Nothing here reads a stream: the firing names its target (domain, root) and the alarm, so
//! a firing aimed at another domain, or an alarm of another kind, is delivered to none of
//! these, and a root that is no UUID delivers nothing instead of failing.

use angzarr_embedded::markup::Outputs;
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::Timestamp;
use runs::{
    RecordAskAlarmReached, RecordLeaseAlarmReached, RunRoot, ASK_EXPIRY_ALARM_PREFIX,
    LEASE_ALARM_PREFIX, RUN_DOMAIN,
};
use scheduler::AlarmFired;
use scheduler_fixture::{DummyRoot, RecordDeadlineAlarmReached, DEADLINE_ALARM, DUMMY_DOMAIN};
use sessions::{RecordTitleAlarmReached, SessionRoot, SESSION_DOMAIN, TITLE_RETRY_ALARM_PREFIX};

use crate::domain::{
    AggregateRoot, Bug, PolicyContext, SchedulerDummyDeliveryPolicy,
    SchedulerDummyDeliveryPolicySends, SchedulerRunsAskDeliveryPolicy,
    SchedulerRunsAskDeliveryPolicySends, SchedulerRunsLeaseDeliveryPolicy,
    SchedulerRunsLeaseDeliveryPolicySends, SchedulerSessionsTitleDeliveryPolicy,
    SchedulerSessionsTitleDeliveryPolicySends,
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

/// `AlarmFired` for a session's titler-retry alarm → `RecordTitleAlarmReached` on the session.
#[derive(Clone, Debug, Default)]
pub struct SessionsTitleDelivery;

impl SchedulerSessionsTitleDeliveryPolicy for SessionsTitleDelivery {
    fn alarm_fired(
        &self,
        fired: &AlarmFired,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<SchedulerSessionsTitleDeliveryPolicySends>, Bug> {
        let ours = |id: &str| id.starts_with(TITLE_RETRY_ALARM_PREFIX);
        Ok(match delivered(fired, SESSION_DOMAIN, ours) {
            Some((root, alarm_id, at)) => Outputs::new().send_to(
                SessionRoot::of(root),
                RecordTitleAlarmReached { alarm_id, at },
            ),
            None => Outputs::new(),
        })
    }
}

/// `AlarmFired` for a run's lease alarm an earlier store armed → `RecordLeaseAlarmReached`.
#[derive(Clone, Debug, Default)]
pub struct RunsLeaseDelivery;

impl SchedulerRunsLeaseDeliveryPolicy for RunsLeaseDelivery {
    fn alarm_fired(
        &self,
        fired: &AlarmFired,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<SchedulerRunsLeaseDeliveryPolicySends>, Bug> {
        let ours = |id: &str| id.starts_with(LEASE_ALARM_PREFIX);
        Ok(match delivered(fired, RUN_DOMAIN, ours) {
            Some((root, alarm_id, at)) => {
                Outputs::new().send_to(RunRoot::of(root), RecordLeaseAlarmReached { alarm_id, at })
            }
            None => Outputs::new(),
        })
    }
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

/// `AlarmFired` for the test-only dummy's deadline → `RecordDeadlineAlarmReached`.
#[derive(Clone, Debug, Default)]
pub struct DummyDelivery;

impl SchedulerDummyDeliveryPolicy for DummyDelivery {
    fn alarm_fired(
        &self,
        fired: &AlarmFired,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<SchedulerDummyDeliveryPolicySends>, Bug> {
        let ours = |id: &str| id == DEADLINE_ALARM;
        Ok(match delivered(fired, DUMMY_DOMAIN, ours) {
            Some((root, alarm_id, at)) => Outputs::new().send_to(
                DummyRoot::of(root),
                RecordDeadlineAlarmReached { alarm_id, at },
            ),
            None => Outputs::new(),
        })
    }
}

#[cfg(test)]
#[path = "delivery.test.rs"]
mod tests;
