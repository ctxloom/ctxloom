//! DefaultFeeder: what a run posted is given to the agent, and told back as a fact. The agent is a
//! list that the host gives; the verdict asks it whether the text was given already.

use std::sync::{Arc, Mutex, PoisonError};

use crate::domain::*;

/// The agent of the spike: what it was given, in order.
pub type Agent = Arc<Mutex<Vec<String>>>;

#[derive(Clone, Debug, Default)]
pub struct DefaultFeeder {
    pub agent: Agent,
    /// The act never ends: the event is recorded and its entry is there, and the process is killed in the middle of the handling.
    pub stall: bool,
    /// The act fails for good (no retry): the event is a dead letter after its few tries.
    pub fail: bool,
}

impl Feeder for DefaultFeeder {
    async fn posted_verdict(
        &self,
        event: &Posted,
        ctx: &ReactorContext,
    ) -> Result<Verdict<Outputs<FeederSends>>, Bug> {
        // Asked before every act, a second try included: given already, the act is not done again and
        // what it would have sent is sent in its place.
        let given = self.agent.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(match given.contains(&event.text) {
            true => Verdict::Skip(handed(ctx, &event.text)),
            false => Verdict::Deliver,
        })
    }

    async fn posted(
        &self,
        event: &Posted,
        ctx: &ReactorContext,
    ) -> Result<Outputs<FeederSends>, Bug> {
        if self.stall {
            std::future::pending::<()>().await;
        }
        if self.fail {
            return Err(Bug::new("pin-proof-feeder-fails"));
        }
        self.agent
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(event.text.clone());
        Ok(handed(ctx, &event.text))
    }

    async fn stream_deleted_verdict(
        &self,
        _ctx: &ReactorContext,
    ) -> Result<Verdict<Outputs<FeederSends>>, Bug> {
        Ok(Verdict::Skip(Outputs::new()))
    }

    async fn stream_ended_verdict(
        &self,
        _ctx: &ReactorContext,
    ) -> Result<Verdict<Outputs<FeederSends>>, Bug> {
        Ok(Verdict::Skip(Outputs::new()))
    }
}

fn handed(ctx: &ReactorContext, text: &str) -> Outputs<FeederSends> {
    let run = RunRoot::of(ctx.source_root().clone());
    Outputs::new().send_to(
        run,
        RecordHandedOver {
            text: text.to_string(),
        },
    )
}
