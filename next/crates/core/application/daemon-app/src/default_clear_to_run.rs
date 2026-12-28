//! DefaultClearToRun: a clear that the worker wished is asked of its run (when it names one), in a reactor of its own so that it is never behind a message
//! that cannot be delivered. A run that has ended needs no clear: the verdict says so, and the event is handled with nothing.

use run::domain::{ClearRun, RunRoot};
use worker::domain::ClearWished;

use crate::default_post_to_run::over;
use crate::domain::*;
use crate::work::{run_uuid, Work};

/// The clear is wished and the reactor is about to ask it of the run: a scenario holds the clear on its way here.
pub const CLEAR_ON_ITS_WAY: worker_ports::Moment =
    worker_ports::Moment::new("daemon-clear-on-its-way");

#[derive(Clone, Default)]
pub struct DefaultClearToRun {
    pub work: Option<Work>,
}

fn nothing() -> Outputs<ClearToRunSends> {
    Outputs::new()
}

impl ClearToRun for DefaultClearToRun {
    async fn clear_wished_verdict(
        &self,
        event: &ClearWished,
        ctx: &ReactorContext,
    ) -> Result<Verdict<Outputs<ClearToRunSends>>, Bug> {
        let work = self
            .work
            .as_ref()
            .ok_or_else(|| Bug::new("daemon-app-without-work"))?;
        Ok(
            match event.run.is_empty() || over(work, ctx, &event.run).await? {
                true => Verdict::Skip(nothing()),
                false => Verdict::Deliver,
            },
        )
    }

    async fn clear_wished(
        &self,
        event: &ClearWished,
        _: &ReactorContext,
    ) -> Result<Outputs<ClearToRunSends>, Bug> {
        if let Some(work) = &self.work {
            work.outside.moments.reached(CLEAR_ON_ITS_WAY);
        }
        Ok(Outputs::new().send_to(RunRoot::of(run_uuid(&event.run)), ClearRun {}))
    }

    async fn stream_deleted_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<ClearToRunSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }

    async fn stream_ended_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<ClearToRunSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }
}
