//! DefaultStopper: ends the agent and everything it started when the run records that a stop was asked. It starts the end and
//! returns; the exit comes back as a fact (the body tells it), and the run records it as a stop.

use std::sync::Arc;

use run::domain::StopAsked;

use crate::domain::*;
use crate::Handling;

#[derive(Clone, Debug, Default)]
pub struct DefaultStopper {
    pub handling: Arc<Handling>,
}

type Said = Result<Outputs<StopperSends>, Bug>;
type Judged = Result<Verdict<Outputs<StopperSends>>, Bug>;

impl Stopper for DefaultStopper {
    async fn stop_asked_verdict(&self, _: &StopAsked, _: &ReactorContext) -> Judged {
        Ok(match self.handling.active() {
            Some(_) if !self.handling.stopped() => Verdict::Deliver,
            _ => Verdict::Skip(Outputs::new()),
        })
    }

    async fn stop_asked(&self, _: &StopAsked, _: &ReactorContext) -> Said {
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
