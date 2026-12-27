//! DefaultSeatAlarm: a seat that is opened sets the alarm for its stop.

use angzarr_scheduler::AlarmOutputs as _;
use pin_proof::domain::Opened;
use pin_proof::STOP;

use crate::domain::*;

#[derive(Clone, Debug, Default)]
pub struct DefaultSeatAlarm;

impl SeatAlarm for DefaultSeatAlarm {
    fn opened(&self, event: &Opened, ctx: &PolicyContext) -> Result<Outputs<SeatAlarmSends>, Bug> {
        let seat = ctx.trigger().stream.clone().unwrap_or_default();
        Ok(Outputs::new().alarm(&seat, STOP, event.stop_by))
    }

    fn stream_deleted(&self, _ctx: &PolicyContext) -> Result<Outputs<SeatAlarmSends>, Bug> {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _ctx: &PolicyContext) -> Result<Outputs<SeatAlarmSends>, Bug> {
        Ok(Outputs::new())
    }
}
