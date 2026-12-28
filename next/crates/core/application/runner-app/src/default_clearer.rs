//! DefaultClearer: ends the agent and everything it started when the run records that a clear is due (no turn runs, and a clear was asked). It
//! starts the end and returns; the exit comes back as a fact, and the run records it as the clear.

use std::sync::Arc;

use run::domain::ClearDue;

use crate::domain::*;
use crate::Handling;

#[derive(Clone, Debug, Default)]
pub struct DefaultClearer {
    pub handling: Arc<Handling>,
}

type Said = Result<Outputs<ClearerSends>, Bug>;
type Judged = Result<Verdict<Outputs<ClearerSends>>, Bug>;

impl Clearer for DefaultClearer {
    async fn clear_due_verdict(&self, _: &ClearDue, _: &ReactorContext) -> Judged {
        Ok(match self.handling.active() {
            Some(_) if !self.handling.stopped() => Verdict::Deliver,
            _ => Verdict::Skip(Outputs::new()),
        })
    }

    async fn clear_due(&self, _: &ClearDue, _: &ReactorContext) -> Said {
        let Some(wiring) = self.handling.active() else {
            return Ok(Outputs::new());
        };
        if !self.handling.first_stop() {
            return Ok(Outputs::new());
        }
        let (body, grace) = (Arc::clone(&wiring.body), wiring.grace);
        drop(wiring.runtime.spawn_blocking(move || body.stop(grace)));
        Ok(Outputs::new())
    }

    async fn stream_deleted_verdict(&self, _: &ReactorContext) -> Judged {
        Ok(Verdict::Skip(Outputs::new()))
    }

    async fn stream_deleted(&self, _: &ReactorContext) -> Said {
        Ok(Outputs::new())
    }

    async fn stream_ended_verdict(&self, _: &ReactorContext) -> Judged {
        Ok(Verdict::Skip(Outputs::new()))
    }

    async fn stream_ended(&self, _: &ReactorContext) -> Said {
        Ok(Outputs::new())
    }
}
