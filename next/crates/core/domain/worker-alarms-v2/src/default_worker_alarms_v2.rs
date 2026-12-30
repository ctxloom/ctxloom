//! DefaultWorkerAlarmsV2: what the worker records that is due at a moment arms an alarm for it. The alarms are the worker's own to judge when
//! they come (it compares the name and the instant with its state), so one that no longer counts changes nothing.

use angzarr_embedded::v1::Cover;
use angzarr_scheduler::AlarmOutputs as _;
use worker_v2::domain::{Asks, CloseAsked, CloseDelayed, PersonAsked, SessionEndWanted};

use crate::domain::*;
use crate::{CLOSE, PERSON};

type Said = Result<Outputs<WorkerAlarmsV2Sends>, Bug>;

#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultWorkerAlarmsV2;

fn worker(ctx: &PolicyContext) -> Cover {
    ctx.trigger().stream.clone().unwrap_or_default()
}

impl WorkerAlarmsV2 for DefaultWorkerAlarmsV2 {
    fn close_asked(&self, e: &CloseAsked, ctx: &PolicyContext) -> Said {
        Ok(Outputs::new().alarm(&worker(ctx), CLOSE, e.until))
    }

    fn session_end_wanted(&self, e: &SessionEndWanted, ctx: &PolicyContext) -> Said {
        Ok(Outputs::new().alarm(&worker(ctx), CLOSE, e.until))
    }

    fn close_delayed(&self, e: &CloseDelayed, ctx: &PolicyContext) -> Said {
        Ok(Outputs::new().alarm(&worker(ctx), CLOSE, e.until))
    }

    fn person_asked(&self, e: &PersonAsked, ctx: &PolicyContext) -> Said {
        // Only the question for the host has a time.
        if e.what != Asks::Host {
            return Ok(Outputs::new());
        }
        Ok(Outputs::new().alarm(&worker(ctx), &format!("{PERSON}{}", e.id), e.until))
    }

    fn stream_deleted(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }
}
