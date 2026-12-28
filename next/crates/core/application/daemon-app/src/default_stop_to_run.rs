//! DefaultStopToRun: a stop that the worker wished is asked of the run, in a reactor of its own so that it is never behind a message
//! that cannot be delivered. A run that has ended needs no stop: the verdict says so, and the event is handled with nothing.

use run::domain::{RunRoot, StopRun};
use worker::domain::StopWished;

use crate::default_post_to_run::over;
use crate::domain::*;
use crate::work::{run_uuid, Work};

/// The stop is wished and the reactor is about to ask it of the run: a test holds the stop on its way here.
pub const STOP_ON_ITS_WAY: worker_ports::Moment =
    worker_ports::Moment::new("daemon-stop-on-its-way");

#[derive(Clone, Default)]
pub struct DefaultStopToRun {
    pub work: Option<Work>,
}

fn nothing() -> Outputs<StopToRunSends> {
    Outputs::new()
}

impl StopToRun for DefaultStopToRun {
    async fn stop_wished_verdict(
        &self,
        event: &StopWished,
        ctx: &ReactorContext,
    ) -> Result<Verdict<Outputs<StopToRunSends>>, Bug> {
        let work = self
            .work
            .as_ref()
            .ok_or_else(|| Bug::new("daemon-app-without-work"))?;
        Ok(match over(work, ctx, &event.run).await? {
            true => Verdict::Skip(nothing()),
            false => Verdict::Deliver,
        })
    }

    async fn stop_wished(
        &self,
        event: &StopWished,
        _: &ReactorContext,
    ) -> Result<Outputs<StopToRunSends>, Bug> {
        if let Some(work) = &self.work {
            work.outside.moments.reached(STOP_ON_ITS_WAY);
        }
        Ok(Outputs::new().send_to(RunRoot::of(run_uuid(&event.run)), StopRun {}))
    }

    async fn stream_deleted_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<StopToRunSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }

    async fn stream_ended_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<StopToRunSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }
}
