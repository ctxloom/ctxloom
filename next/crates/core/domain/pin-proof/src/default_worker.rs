//! DefaultWorker: a worker that is opened waits for its stop, which an alarm brings.

use angzarr_embedded::Timestamp;

use crate::domain::*;
use crate::STOP;

#[derive(Clone, Debug, Default)]
pub struct DefaultWorker {
    /// When it is to be stopped, while it waits for that.
    stop_by: Option<Timestamp>,
}

impl Worker for DefaultWorker {
    fn open(&self, cmd: &Open, _ctx: &Context) -> Result<OpenEmits<Self>, Failed<Unrefusable>> {
        Ok(Opened {
            name: cmd.name.clone(),
            stop_by: cmd.stop_by,
        }
        .into())
    }

    fn stop(&self, _cmd: &Stop, _ctx: &Context) -> Result<StopEmits<Self>, Failed<Unrefusable>> {
        Ok(StopDue {}.into())
    }

    fn record_alarm(
        &self,
        fact: &RecordAlarm,
        _ctx: &Context,
    ) -> Result<WorkerRecordAlarmEmits, Bug> {
        // An alarm that was cancelled or moved crosses this one: compare it with the state.
        let due = fact.alarm_id == STOP && self.stop_by == Some(fact.at);
        Ok(match due {
            true => StopDue {}.into(),
            false => WorkerRecordAlarmEmits::none(),
        })
    }

    fn record_heard(&self, fact: &RecordHeard, _ctx: &Context) -> Result<RecordHeardEmits, Bug> {
        Ok(Heard {
            text: fact.text.clone(),
        }
        .into())
    }

    fn apply_heard(_state: &mut Self, _event: &Heard, _page: &PageContext<'_>) {}

    fn apply_opened(state: &mut Self, event: &Opened, _page: &PageContext<'_>) {
        state.stop_by = Some(event.stop_by);
    }

    fn apply_stop_due(state: &mut Self, _event: &StopDue, _page: &PageContext<'_>) {
        state.stop_by = None;
    }
}
