//! The titler's backoff policy: a retryable titler failure on a session arms its retry alarm
//! with the scheduler. The decision is `sessions::ArmsTitleRetry::failed`; this carries it to
//! the scheduler stream it names.

use angzarr_embedded::markup::{Outputs, Refused};
use scheduler::SchedulerRoot;
use sessions::{ArmsTitleRetry, TitleFailed};

use crate::bugs::REFUSAL_UNANSWERED;
use crate::domain::{
    AggregateRoot, ArmsTitleRetryPolicy, ArmsTitleRetryPolicyCommand, ArmsTitleRetryPolicyRefusal,
    ArmsTitleRetryPolicyRefusalSends, ArmsTitleRetryPolicySends, Bug, PolicyContext,
};

/// `TitleFailed` on a session → `ArmAlarm` for its retry, when one follows.
#[derive(Clone, Debug, Default)]
pub struct ArmsTitleRetryOnFailure;

impl ArmsTitleRetryPolicy for ArmsTitleRetryOnFailure {
    fn title_failed(
        &self,
        failed: &TitleFailed,
        ctx: &PolicyContext,
    ) -> Result<Outputs<ArmsTitleRetryPolicySends>, Bug> {
        let trigger = ctx.trigger().stream.clone().unwrap_or_default();
        Ok(
            match ArmsTitleRetry.failed(
                failed,
                ctx.recorded_at(),
                &ctx.source_root().value,
                trigger,
            ) {
                Some((scheduler, arm)) => Outputs::new().send_to(SchedulerRoot::of(scheduler), arm),
                None => Outputs::new(),
            },
        )
    }

    /// An arming is refused only for an empty alarm id or a target another stream owns: neither
    /// can come of a failure the session recorded.
    fn refused(
        &self,
        _command: ArmsTitleRetryPolicyCommand,
        refusal: ArmsTitleRetryPolicyRefusal,
        _ctx: &Refused,
    ) -> Result<Outputs<ArmsTitleRetryPolicyRefusalSends>, Bug> {
        let refusal = match refusal {
            ArmsTitleRetryPolicyRefusal::AlarmIdEmpty(_) => "AlarmIdEmpty",
            ArmsTitleRetryPolicyRefusal::TargetMismatch(_) => "TargetMismatch",
        };
        Err(Bug::new(REFUSAL_UNANSWERED)
            .arg("command", "ArmAlarm")
            .arg("refusal", refusal))
    }
}

#[cfg(test)]
#[path = "title_retry.test.rs"]
mod tests;
