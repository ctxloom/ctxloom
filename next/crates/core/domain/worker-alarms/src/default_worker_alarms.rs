//! DefaultSeatAlarms: what the seat records that is due at a moment arms an alarm for it, and what makes it void
//! cancels the alarm. The alarms are the seat's own to judge when they come (`seat::RESTART`, `GIVE_UP`, `STOP`),
//! so a cancel that crosses one is no harm; this keeps the scheduler's list to what is still waited for.

use angzarr_embedded::v1::Cover;
use angzarr_scheduler::AlarmOutputs as _;
use seat::domain::{
    GiveUpDue, RestartDue, RunEnded, RunWished, SeatClosed, SeatGivenUp, SeatStopped, StopWished,
    TitleRetryDue,
};
use seat::{GIVE_UP, RESTART, STOP, TITLE_RETRY};

use crate::domain::*;

type Said = Result<Outputs<SeatAlarmsSends>, Bug>;

#[derive(Clone, Debug, Default)]
pub struct DefaultSeatAlarms;

/// The seat whose event this follows: the alarms are its own.
fn seat(ctx: &PolicyContext) -> Cover {
    ctx.trigger().stream.clone().unwrap_or_default()
}

impl SeatAlarms for DefaultSeatAlarms {
    fn stop_wished(&self, event: &StopWished, ctx: &PolicyContext) -> Said {
        Ok(Outputs::new().alarm(&seat(ctx), STOP, event.stop_by))
    }

    fn restart_due(&self, event: &RestartDue, ctx: &PolicyContext) -> Said {
        Ok(Outputs::new().alarm(&seat(ctx), RESTART, event.at))
    }

    fn give_up_due(&self, event: &GiveUpDue, ctx: &PolicyContext) -> Said {
        Ok(Outputs::new().alarm(&seat(ctx), GIVE_UP, event.at))
    }

    fn title_retry_due(&self, event: &TitleRetryDue, ctx: &PolicyContext) -> Said {
        Ok(Outputs::new().alarm(&seat(ctx), TITLE_RETRY, event.at))
    }

    /// A stop makes what is due void; the alarm of the stop itself stays until the run ends.
    fn seat_stopped(&self, _: &SeatStopped, ctx: &PolicyContext) -> Said {
        let seat = seat(ctx);
        Ok(Outputs::new()
            .cancel_alarm(&seat, RESTART)
            .cancel_alarm(&seat, GIVE_UP))
    }

    fn seat_closed(&self, _: &SeatClosed, ctx: &PolicyContext) -> Said {
        let seat = seat(ctx);
        Ok(Outputs::new()
            .cancel_alarm(&seat, RESTART)
            .cancel_alarm(&seat, GIVE_UP)
            .cancel_alarm(&seat, STOP))
    }

    /// The end of the run is the stop's confirmation.
    fn run_ended(&self, _: &RunEnded, ctx: &PolicyContext) -> Said {
        Ok(Outputs::new().cancel_alarm(&seat(ctx), STOP))
    }

    /// A run that is wished some other way than by the alarm (a resume, a message) is what was due.
    fn run_wished(&self, _: &RunWished, ctx: &PolicyContext) -> Said {
        let seat = seat(ctx);
        Ok(Outputs::new()
            .cancel_alarm(&seat, RESTART)
            .cancel_alarm(&seat, GIVE_UP))
    }

    fn seat_given_up(&self, _: &SeatGivenUp, ctx: &PolicyContext) -> Said {
        Ok(Outputs::new().cancel_alarm(&seat(ctx), GIVE_UP))
    }

    fn stream_deleted(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }
}
