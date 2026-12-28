//! DefaultWorkerAlarm: a worker that is opened sets the alarm for its stop.

use angzarr_scheduler::AlarmOutputs as _;
use pin_proof::domain::Opened;
use pin_proof::STOP;

use crate::domain::*;

#[derive(Clone, Debug, Default)]
pub struct DefaultWorkerAlarm;

impl WorkerAlarm for DefaultWorkerAlarm {
    fn opened(
        &self,
        event: &Opened,
        ctx: &PolicyContext,
    ) -> Result<Outputs<WorkerAlarmSends>, Bug> {
        let worker = ctx.trigger().stream.clone().unwrap_or_default();
        Ok(Outputs::new().alarm(&worker, STOP, event.stop_by))
    }

    fn stream_deleted(&self, _ctx: &PolicyContext) -> Result<Outputs<WorkerAlarmSends>, Bug> {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _ctx: &PolicyContext) -> Result<Outputs<WorkerAlarmSends>, Bug> {
        Ok(Outputs::new())
    }
}
