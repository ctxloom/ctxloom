//! What a hosted child says, recorded as the run's and session's facts the
//! moment it is said (pattern 3 of the messages-only design): the pump of a
//! child's observations owns one [`Recorder`] and hands each observation to
//! it. Nothing is queued in memory for the loop to take up later; what the
//! loop learns of a child it learns from the run's stream (a run that ended
//! is a child that exited).

use std::sync::Arc;

use run_ports::{BoxFuture, ChildObservation, Edge};
use runner_core::Written;
use runs_application::{Facts, Identity};

use crate::ports::Recording;

/// Records one hosted child's observations.
pub(crate) struct Recorder<E: Edge> {
    pub edge: Arc<E>,
    pub who: Identity,
    /// Where its engine writes its transcripts: a bind names the transcript
    /// of its native id, as the engine's hook would (D-N51).
    pub transcripts: Option<String>,
    /// The session its engine's report must name (the id set at its start or
    /// resumed); none for an engine that names its own.
    pub expected: Option<String>,
}

impl<E: Edge> Recorder<E> {
    /// Record `observation`; what is worth saying in the log, if anything.
    async fn say(&self, observation: ChildObservation) -> Option<String> {
        let fact =
            runner_core::verified(self.expected.as_deref(), runner_core::fact_of(observation)?);
        let facts = Facts::new(Arc::clone(&self.edge));
        let who = &self.who;
        let mut said = Vec::new();
        for record in runner_core::written(&fact, self.transcripts.as_deref()) {
            let recorded = match record {
                Written::Runner(fact) => facts.record(who, fact).await,
                Written::Observed(observation) => facts.observe(who, &observation).await,
                Written::Fed(fed) => facts.turn_fed(&who.run, fed.turn, &fed.message_ids).await,
                Written::Unhanded(lost, ordinal) => {
                    facts
                        .held_lost(&who.run, lost.turn, &lost.message_ids, ordinal)
                        .await
                }
            };
            if let Err(error) = recorded {
                said.push(format!("{}: not recorded: {error:?}", who.harp));
            }
        }
        if let runner_core::Fact::RunExited { exit, .. } = fact {
            said.push(format!("{}: exited {exit:?}", who.harp));
        }
        (!said.is_empty()).then(|| said.join("\n"))
    }
}

impl<E: Edge + 'static> Recording for Recorder<E> {
    fn record(&self, observation: ChildObservation) -> BoxFuture<'_, Option<String>> {
        Box::pin(self.say(observation))
    }
}
