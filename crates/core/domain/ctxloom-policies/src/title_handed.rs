//! A handed titler launch's alarm, as the policies carry it to the scheduler and back: a launch
//! handed (`OneShotHanded`) arms `sessions::title_handed_alarm` on its session's scheduler
//! stream; the run enqueued for the attempt cancels it; an alarm that fires first records the
//! attempt as a failed one, retryable, coded `title-launch-lost`. The session's own failures
//! decide the rest: it records an attempt only for the failures it holds plus one, so a firing
//! for an attempt already failed or answered records nothing, and the failure's own retry
//! alarm gives the attempt after it, under a new key (rule 6).
//!
//! Nothing here reads a stream: the handed event and the run's enqueue each name the session
//! and the attempt, and the firing names its target.

use angzarr_embedded::markup::{Outputs, Refused};
use angzarr_embedded::v1::Uuid;
use runs::RunEnqueued;
use scheduler::{stream_for, AlarmFired, ArmAlarm, CancelAlarm, SchedulerRoot, Stream};
use sessions::{
    title_handed_alarm, title_handed_at, title_handed_attempt, OneShotHanded, RecordTitleFailed,
    SessionRoot, TitleFailureKind, SESSION_DOMAIN, TITLE_LAUNCH_LOST,
};

use crate::bugs::REFUSAL_UNANSWERED;
use crate::domain::{
    AggregateRoot, Bug, PolicyContext, SchedulerSessionsTitleHandedDeliveryPolicy,
    SchedulerSessionsTitleHandedDeliveryPolicySends, TitleHandedPolicy, TitleHandedPolicyCommand,
    TitleHandedPolicyRefusal, TitleHandedPolicyRefusalSends, TitleHandedPolicySends,
};

/// The scheduler stream of the session whose stream is `root` in `edition`, and the target an
/// alarm on it is armed for.
fn scheduler_of(root: &[u8], edition: Option<String>) -> (SchedulerRoot, Stream) {
    let target = Stream {
        domain: SESSION_DOMAIN.to_string(),
        root: root.to_vec(),
        edition,
    };
    (SchedulerRoot::of(stream_for(&target)), target)
}

/// A titler launch handed → its alarm armed; the run enqueued for the attempt → the alarm
/// cancelled.
#[derive(Clone, Debug, Default)]
pub struct TitleHanded;

impl TitleHandedPolicy for TitleHanded {
    fn one_shot_handed(
        &self,
        handed: &OneShotHanded,
        ctx: &PolicyContext,
    ) -> Result<Outputs<TitleHandedPolicySends>, Bug> {
        let root = ctx.source_root().value.to_vec();
        let edition = ctx.trigger().stream.clone().unwrap_or_default().edition;
        let (scheduler, target) = scheduler_of(&root, edition);
        Ok(Outputs::new().send_to(
            scheduler,
            ArmAlarm {
                target,
                alarm_id: title_handed_alarm(&root, &handed.retitle, handed.attempt),
                at: title_handed_at(ctx.recorded_at()),
            },
        ))
    }

    fn run_enqueued(
        &self,
        enqueued: &RunEnqueued,
        ctx: &PolicyContext,
    ) -> Result<Outputs<TitleHandedPolicySends>, Bug> {
        // Only a titler's run claims an attempt, and one with no session id claims nothing.
        let Some(purpose) = enqueued.spec.as_ref().and_then(|spec| spec.title.as_ref()) else {
            return Ok(Outputs::new());
        };
        let Ok(session) = uuid::Uuid::parse_str(&purpose.session) else {
            return Ok(Outputs::new());
        };
        let edition = ctx.trigger().stream.clone().unwrap_or_default().edition;
        let (scheduler, _) = scheduler_of(session.as_bytes(), edition);
        Ok(Outputs::new().send_to(
            scheduler,
            CancelAlarm {
                alarm_id: title_handed_alarm(session.as_bytes(), &purpose.retitle, purpose.attempt),
            },
        ))
    }

    /// An arming is refused only for an empty alarm id or a target another stream owns, and a
    /// cancel of an alarm never armed or already settled is recorded as nothing: none can come
    /// of a launch the session recorded.
    fn refused(
        &self,
        _command: TitleHandedPolicyCommand,
        refusal: TitleHandedPolicyRefusal,
        _ctx: &Refused,
    ) -> Result<Outputs<TitleHandedPolicyRefusalSends>, Bug> {
        let refusal = match refusal {
            TitleHandedPolicyRefusal::AlarmIdEmpty(_) => "AlarmIdEmpty",
            TitleHandedPolicyRefusal::TargetMismatch(_) => "TargetMismatch",
        };
        Err(Bug::new(REFUSAL_UNANSWERED)
            .arg("command", "ArmAlarm")
            .arg("refusal", refusal))
    }
}

/// `AlarmFired` for a title-handed alarm → the session told its attempt failed, retryable,
/// `title-launch-lost`. The session records it only for the attempt that follows its failures
/// so far: a firing that raced an enqueue's cancel, or an attempt failed some other way, is a
/// duplicate it records nothing for.
#[derive(Clone, Debug, Default)]
pub struct SessionsTitleHandedDelivery;

impl SchedulerSessionsTitleHandedDeliveryPolicy for SessionsTitleHandedDelivery {
    fn alarm_fired(
        &self,
        fired: &AlarmFired,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<SchedulerSessionsTitleHandedDeliveryPolicySends>, Bug> {
        let root = <[u8; 16]>::try_from(fired.target.root.as_slice()).ok();
        let attempt = title_handed_attempt(&fired.alarm_id);
        Ok(match (root, attempt) {
            (Some(root), Some((retitle, attempt))) if fired.target.domain == SESSION_DOMAIN => {
                Outputs::new().send_to(
                    SessionRoot::of(Uuid::from_bytes(root)),
                    RecordTitleFailed {
                        retitle,
                        reason: TITLE_LAUNCH_LOST.to_string(),
                        attempt,
                        kind: TitleFailureKind::Retryable,
                        inputs: String::new(),
                    },
                )
            }
            _ => Outputs::new(),
        })
    }
}

#[cfg(test)]
#[path = "title_handed.test.rs"]
mod tests;
