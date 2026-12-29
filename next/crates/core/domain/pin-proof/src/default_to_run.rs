//! DefaultToRun: a worker that is opened posts its first message to the run, which is in another process.

use crate::domain::*;

#[derive(Clone, Debug, Default)]
pub struct DefaultToRun {
    /// The handling never ends (its thread waits): the process is killed in the middle of it, its entry in the outbox still there.
    pub stall: bool,
}

impl ToRun for DefaultToRun {
    fn opened(&self, event: &Opened, ctx: &PolicyContext) -> Result<Outputs<ToRunSends>, Bug> {
        if self.stall {
            loop {
                std::thread::park();
            }
        }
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
