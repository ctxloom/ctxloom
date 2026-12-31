//! DefaultAlarms: what the session records that is due at a moment arms an alarm for it. The alarms are the session's own to judge
//! when they come: it compares the name and the instant with its state, so one that no longer counts changes nothing.

use angzarr_embedded::v1::Cover;
use angzarr_embedded::Timestamp;
use angzarr_scheduler::AlarmOutputs as _;
use session::domain::{
    EndAsked, RunEnded, RunnerLost, StartMade, StartWanted, StopAsked, TitleCalled, TitleFailed,
};

use crate::domain::*;
use crate::{RESTART, RUNNER, TITLE};

type Said = Result<Outputs<AlarmsSends>, Bug>;

#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultAlarms;

/// The session whose event this follows: the alarms are its own.
fn session(ctx: &PolicyContext) -> Cover {
    ctx.trigger().stream.clone().unwrap_or_default()
}

fn arm(ctx: &PolicyContext, name: &str, at: Timestamp) -> Said {
    Ok(Outputs::new().alarm(&session(ctx), name, at))
}

/// Whether the instant says a moment: the unset one is the start of time, and nothing is due then.
fn set(at: Timestamp) -> bool {
    at != Timestamp::UNIX_EPOCH
}

impl Alarms for DefaultAlarms {
    fn start_wanted(&self, event: &StartWanted, ctx: &PolicyContext) -> Said {
        arm(ctx, RUNNER, event.until)
    }

    fn start_made(&self, event: &StartMade, ctx: &PolicyContext) -> Said {
        // A start with no time (a program at a person's terminal) sets no alarm.
        if !set(event.until) {
            return Ok(Outputs::new());
        }
        arm(ctx, RUNNER, event.until)
    }

    fn stop_asked(&self, event: &StopAsked, ctx: &PolicyContext) -> Said {
        if event.run.is_empty() || !set(event.until) {
            return Ok(Outputs::new());
        }
        arm(ctx, RUNNER, event.until)
    }

    fn end_asked(&self, event: &EndAsked, ctx: &PolicyContext) -> Said {
        arm(ctx, RUNNER, event.until)
    }

    fn runner_lost(&self, event: &RunnerLost, ctx: &PolicyContext) -> Said {
        arm(ctx, RUNNER, event.until)
    }

    fn run_ended(&self, event: &RunEnded, ctx: &PolicyContext) -> Said {
        if !event.plans {
            return Ok(Outputs::new());
        }
        arm(ctx, RESTART, event.next_try)
    }

    fn title_called(&self, event: &TitleCalled, ctx: &PolicyContext) -> Said {
        arm(ctx, TITLE, event.until)
    }

    fn title_failed(&self, event: &TitleFailed, ctx: &PolicyContext) -> Said {
        if event.never {
            return Ok(Outputs::new());
        }
        arm(ctx, TITLE, event.again)
    }

    fn stream_deleted(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }
}

#[cfg(test)]
#[path = "default_alarms.test.rs"]
mod tests;
