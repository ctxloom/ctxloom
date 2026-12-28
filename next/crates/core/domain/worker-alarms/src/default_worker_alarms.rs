//! DefaultWorkerAlarms: what the worker records that is due at a moment arms an alarm for it, and what makes it void
//! cancels the alarm. The alarms are the worker's own to judge when they come (`worker::RESTART`, `GIVE_UP`, `STOP`),
//! so a cancel that crosses one is no harm; this keeps the scheduler's list to what is still waited for.

use angzarr_embedded::v1::Cover;
use angzarr_scheduler::AlarmOutputs as _;
use worker::domain::{
    GiveUpDue, RestartDue, RunEnded, RunWished, StopWished, TitleRetryDue, WorkerClosed,
    WorkerGivenUp, WorkerStopped,
};
use worker::{GIVE_UP, RESTART, STOP, TITLE_RETRY};

use crate::domain::*;

type Said = Result<Outputs<WorkerAlarmsSends>, Bug>;

#[derive(Clone, Debug, Default)]
pub struct DefaultWorkerAlarms;

/// The worker whose event this follows: the alarms are its own.
fn worker(ctx: &PolicyContext) -> Cover {
    ctx.trigger().stream.clone().unwrap_or_default()
}

impl WorkerAlarms for DefaultWorkerAlarms {
    fn stop_wished(&self, event: &StopWished, ctx: &PolicyContext) -> Said {
        Ok(Outputs::new().alarm(&worker(ctx), STOP, event.stop_by))
    }

    fn restart_due(&self, event: &RestartDue, ctx: &PolicyContext) -> Said {
        Ok(Outputs::new().alarm(&worker(ctx), RESTART, event.at))
    }

    fn give_up_due(&self, event: &GiveUpDue, ctx: &PolicyContext) -> Said {
        Ok(Outputs::new().alarm(&worker(ctx), GIVE_UP, event.at))
    }

    fn title_retry_due(&self, event: &TitleRetryDue, ctx: &PolicyContext) -> Said {
        Ok(Outputs::new().alarm(&worker(ctx), TITLE_RETRY, event.at))
    }

    /// A stop makes what is due void; the alarm of the stop itself stays until the run ends.
    fn worker_stopped(&self, _: &WorkerStopped, ctx: &PolicyContext) -> Said {
        let worker = worker(ctx);
        Ok(Outputs::new()
            .cancel_alarm(&worker, RESTART)
            .cancel_alarm(&worker, GIVE_UP))
    }

    fn worker_closed(&self, _: &WorkerClosed, ctx: &PolicyContext) -> Said {
        let worker = worker(ctx);
        Ok(Outputs::new()
            .cancel_alarm(&worker, RESTART)
            .cancel_alarm(&worker, GIVE_UP)
            .cancel_alarm(&worker, STOP))
    }

    /// The end of the run is the stop's confirmation.
    fn run_ended(&self, _: &RunEnded, ctx: &PolicyContext) -> Said {
        Ok(Outputs::new().cancel_alarm(&worker(ctx), STOP))
    }

    /// A run that is wished some other way than by the alarm (a resume, a message) is what was due.
    fn run_wished(&self, _: &RunWished, ctx: &PolicyContext) -> Said {
        let worker = worker(ctx);
        Ok(Outputs::new()
            .cancel_alarm(&worker, RESTART)
            .cancel_alarm(&worker, GIVE_UP))
    }

    fn worker_given_up(&self, _: &WorkerGivenUp, ctx: &PolicyContext) -> Said {
        Ok(Outputs::new().cancel_alarm(&worker(ctx), GIVE_UP))
    }

    fn stream_deleted(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }
}
