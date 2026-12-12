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

use angzarr_embedded::coded_diagnostic::Report;
use angzarr_embedded::markup::{Commands, Policy, PolicyContext};
use angzarr_embedded::{Any, Payload as _, Registry};
use runs::{ask_expiry_alarm, ask_expiry_at, RunAggregate, RunEvent};
use scheduler::{stream_for, ArmAlarm, CancelAlarm, SchedulerAggregate, Stream};

/// A run's ask events → its expiry alarm armed and cancelled on the scheduler.
pub(crate) struct AskExpiry;

impl Policy for AskExpiry {
    const NAME: &'static str = "ctxloom-policies::approval_expiry";
    type Source = RunAggregate;
    type Target = SchedulerAggregate;

    fn on_event(
        &self,
        event: &Any,
        ctx: &PolicyContext,
    ) -> Result<Option<Commands<SchedulerAggregate>>, Report> {
        let root = ctx.source_root().value.to_vec();
        let trigger = ctx.trigger().stream.clone().unwrap_or_default();
        let target = Stream {
            domain: trigger.domain,
            root: root.clone(),
            edition: trigger.edition,
        };
        let scheduler = stream_for(&target);
        let event = RunEvent::from_any(event).map_err(|e| Report::of(&e))?;
        Ok(match event {
            RunEvent::RunAsked(asked) if asked.timeout_seconds > 0 => Some(Commands::none().to(
                scheduler,
                ArmAlarm {
                    target,
                    alarm_id: ask_expiry_alarm(&root, &asked.request_id),
                    at: ask_expiry_at(ctx.recorded_at(), asked.timeout_seconds),
                },
            )),
            RunEvent::RunAskAnswered(answered) => {
                Some(cancelled(scheduler, &root, &answered.request_id))
            }
            RunEvent::RunAskWithdrawn(withdrawn) => {
                Some(cancelled(scheduler, &root, &withdrawn.request_id))
            }
            _ => None,
        })
    }
}

/// The cancel of the expiry of the ask `request_id` of the run rooted at `root`.
fn cancelled(
    scheduler: angzarr_embedded::v1::Uuid,
    root: &[u8],
    request_id: &str,
) -> Commands<SchedulerAggregate> {
    Commands::none().to(
        scheduler,
        CancelAlarm {
            alarm_id: ask_expiry_alarm(root, request_id),
        },
    )
}

/// Registers this module's policies on `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry
        .policy(AskExpiry)
        .expect("the ask-expiry policy registers once");
}

#[cfg(test)]
#[path = "approval_expiry.test.rs"]
mod tests;
