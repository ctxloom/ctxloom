//! The scheduler aggregate on angzarr-embedded's markup: one stream per
//! target stream, holding that target's alarms.
//!
//! Arming and cancelling are commands, refusable (OD-3); the clock's
//! `RecordAlarmDue` is a fact, never refused, and records nothing it cannot use.

use angzarr_embedded::markup::{Context, Failed, PageContext, Report, Unrefusable};

use crate::{
    apply, instant, stream_for, stream_text, AlarmArmed, AlarmCancelled, AlarmFired, AlarmIdEmpty,
    ArmAlarm, ArmAlarmEmits, ArmAlarmRefuses, Bug, CancelAlarm, CancelAlarmEmits, RecordAlarmDue,
    RecordAlarmDueEmits, Scheduler, SchedulerRejection, SchedulerState, TargetMismatch,
};

/// The scheduler aggregate: one stream's alarms, folded.
#[derive(Clone, Debug, Default)]
pub struct SchedulerAggregate {
    scheduler: SchedulerState,
}

impl SchedulerAggregate {
    /// The folded stream.
    pub fn state(&self) -> &SchedulerState {
        &self.scheduler
    }
}

impl SchedulerAggregate {
    /// The arming: refused with no alarm id or for a stream that is not the
    /// target's own; none when the alarm is settled already.
    fn armed(
        &self,
        ctx: &Context,
        cmd: ArmAlarm,
    ) -> Result<Option<AlarmArmed>, SchedulerRejection> {
        if cmd.alarm_id.is_empty() {
            return Err(SchedulerRejection::AlarmIdEmpty);
        }
        let here = ctx.command.cover.as_ref();
        let own = Some(&stream_for(&cmd.target)) == here.and_then(|cover| cover.root.as_ref())
            && cmd.target.edition.as_deref().filter(|e| !e.is_empty())
                == here
                    .and_then(|cover| cover.edition.as_deref())
                    .filter(|e| !e.is_empty());
        if !own {
            return Err(SchedulerRejection::TargetMismatch {
                stream: here.map(crate::cover_text).unwrap_or_default(),
                target: stream_text(&cmd.target),
            });
        }
        let alarm = self.scheduler.alarms.get(&cmd.alarm_id);
        let settled = alarm.is_some_and(|alarm| {
            alarm.armed.as_ref().map(instant) == Some(instant(&cmd.at))
                || alarm.reached.contains(&instant(&cmd.at))
        });
        Ok((!settled).then_some(AlarmArmed {
            target: cmd.target,
            alarm_id: cmd.alarm_id,
            at: cmd.at,
        }))
    }
}
/// The folded stream as its anchor.
pub(crate) fn anchor_of(state: &SchedulerState) -> crate::domain::SchedulerState {
    crate::domain::SchedulerState {
        target: state.target.clone(),
        alarms: state
            .alarms
            .iter()
            .map(|(alarm_id, alarm)| crate::domain::AlarmSnapshot {
                alarm_id: alarm_id.clone(),
                armed: alarm.armed,
                reached: alarm
                    .reached
                    .iter()
                    .map(|&(seconds, nanos)| angzarr_embedded::Timestamp { seconds, nanos })
                    .collect(),
            })
            .collect(),
    }
}

/// The stream an anchor holds.
pub(crate) fn state_of(anchor: crate::domain::SchedulerState) -> SchedulerState {
    SchedulerState {
        target: anchor.target,
        alarms: anchor
            .alarms
            .into_iter()
            .map(|alarm| {
                (
                    alarm.alarm_id,
                    crate::AlarmState {
                        armed: alarm.armed,
                        reached: alarm.reached.iter().map(instant).collect(),
                    },
                )
            })
            .collect(),
    }
}

/// The scheduler's generated interface: the proto declares each command's emits and
/// refusals, and the adapter registered by `register_scheduler` carries the rest.
impl Scheduler for SchedulerAggregate {
    /// Arm an alarm for the stream's target. Re-arming moves it. Nothing is
    /// recorded when the alarm is armed there already, or has been reached
    /// at that instant (the same alarm at the same instant is the same fact).
    fn arm_alarm(
        &self,
        cmd: &ArmAlarm,
        ctx: &Context,
    ) -> Result<ArmAlarmEmits<Self>, Failed<ArmAlarmRefuses>> {
        match self.armed(ctx, cmd.clone()) {
            Ok(Some(armed)) => Ok(armed.into()),
            Ok(None) => Ok(ArmAlarmEmits::none()),
            Err(SchedulerRejection::AlarmIdEmpty) => Err(Failed::rejected(AlarmIdEmpty {})),
            Err(SchedulerRejection::TargetMismatch { stream, target }) => {
                Err(Failed::rejected(TargetMismatch { stream, target }))
            }
        }
    }

    /// Withdraw an armed alarm; anything else records nothing.
    fn cancel_alarm(
        &self,
        cmd: &CancelAlarm,
        _ctx: &Context,
    ) -> Result<CancelAlarmEmits<Self>, Failed<Unrefusable>> {
        let armed = self
            .scheduler
            .alarms
            .get(&cmd.alarm_id)
            .is_some_and(|alarm| alarm.armed.is_some());
        Ok(if armed {
            AlarmCancelled {
                alarm_id: cmd.alarm_id.clone(),
            }
            .into()
        } else {
            CancelAlarmEmits::none()
        })
    }

    /// The clock says an instant is reached. Fires the alarm only if it is
    /// armed at exactly this instant; a moved, cancelled or fired alarm
    /// records nothing.
    fn record_alarm_due(
        &self,
        fact: &RecordAlarmDue,
        _ctx: &Context,
    ) -> Result<RecordAlarmDueEmits, Bug> {
        let alarm = self.scheduler.alarms.get(&fact.alarm_id);
        let armed =
            alarm.is_some_and(|alarm| alarm.armed.as_ref().map(instant) == Some(instant(&fact.at)));
        let fired = self.scheduler.target.clone().filter(|_| armed);
        Ok(match fired {
            Some(target) => AlarmFired {
                target,
                alarm_id: fact.alarm_id.clone(),
                at: fact.at.clone(),
            }
            .into(),
            None => RecordAlarmDueEmits::none(),
        })
    }

    fn apply_alarm_armed(state: &mut Self, event: &AlarmArmed, _page: &PageContext<'_>) {
        apply(&mut state.scheduler, &event.clone().into());
    }

    fn apply_alarm_cancelled(state: &mut Self, event: &AlarmCancelled, _page: &PageContext<'_>) {
        apply(&mut state.scheduler, &event.clone().into());
    }

    fn apply_alarm_fired(state: &mut Self, event: &AlarmFired, _page: &PageContext<'_>) {
        apply(&mut state.scheduler, &event.clone().into());
    }

    /// Snapshots the folded stream as its anchor, which holds the target and
    /// every alarm with its armed instant and the instants it was reached at.
    fn snapshot(&self) -> Option<crate::domain::SchedulerState> {
        Some(anchor_of(&self.scheduler))
    }

    fn restore(&mut self, anchor: crate::domain::SchedulerState) -> Result<(), Report> {
        self.scheduler = state_of(anchor);
        Ok(())
    }
}

#[cfg(test)]
#[path = "aggregate.test.rs"]
mod tests;
