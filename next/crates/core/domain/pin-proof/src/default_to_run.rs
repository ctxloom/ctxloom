//! DefaultToRun: a worker that is opened posts its first message to the run, which is in another process.

use crate::domain::*;

#[derive(Clone, Debug, Default)]
pub struct DefaultToRun;

impl ToRun for DefaultToRun {
    fn opened(&self, event: &Opened, ctx: &PolicyContext) -> Result<Outputs<ToRunSends>, Bug> {
        let run = RunRoot::of(ctx.source_root().clone());
        Ok(Outputs::new().send_to(
            run,
            Post {
                text: format!("welcome {}", event.name),
            },
        ))
    }

    fn stream_deleted(&self, _ctx: &PolicyContext) -> Result<Outputs<ToRunSends>, Bug> {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _ctx: &PolicyContext) -> Result<Outputs<ToRunSends>, Bug> {
        Ok(Outputs::new())
    }
}
