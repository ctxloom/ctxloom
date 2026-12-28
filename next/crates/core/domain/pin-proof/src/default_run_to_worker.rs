//! DefaultRunToWorker: what the run posted is told to its worker, in another process, as a fact.

use crate::domain::*;

#[derive(Clone, Debug, Default)]
pub struct DefaultRunToWorker;

impl RunToWorker for DefaultRunToWorker {
    fn posted(
        &self,
        event: &Posted,
        ctx: &PolicyContext,
    ) -> Result<Outputs<RunToWorkerSends>, Bug> {
        let worker = WorkerRoot::of(ctx.source_root().clone());
        Ok(Outputs::new().send_to(
            worker,
            RecordHeard {
                text: event.text.clone(),
            },
        ))
    }

    fn stream_deleted(&self, _ctx: &PolicyContext) -> Result<Outputs<RunToWorkerSends>, Bug> {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _ctx: &PolicyContext) -> Result<Outputs<RunToWorkerSends>, Bug> {
        Ok(Outputs::new())
    }
}
