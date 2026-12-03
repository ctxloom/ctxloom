//! What a hosted child says, recorded as the run's and session's facts the
//! moment it is said (pattern 3 of the messages-only design): the pump of a
//! child's observations owns one [`Recorder`] and hands each observation to
//! it. Nothing is queued in memory for the loop to take up later; what the
//! loop learns of a child it learns from the run's stream (a run that ended
//! is a child that exited).

use std::sync::Arc;

use daemon_board::Boards;
use run_ports::{BoxFuture, ChildObservation, Edge, FailureClass, TurnOutcome};
use runs_application::{Facts, Identity, RunnerFact};
use session_policies::RunAt;

use crate::ports::Recording;

/// Records one hosted child's observations.
pub(crate) struct Recorder<E: Edge> {
    pub edge: Arc<E>,
    pub who: Identity,
    pub at: RunAt,
    /// Where its engine writes its transcripts: a bind names the transcript
    /// of its native id, as the engine's hook would (D-N51).
    pub transcripts: Option<String>,
    /// The board: the turn a message belongs to is the run stream's
    /// `TurnQueued` of it.
    pub board: Boards,
}

fn failure_class(class: FailureClass) -> runs::TurnFailureClass {
    match class {
        FailureClass::RateLimited => runs::TurnFailureClass::RateLimited,
        FailureClass::CredentialRefused => runs::TurnFailureClass::CredentialRefused,
        FailureClass::EngineError => runs::TurnFailureClass::EngineError,
        FailureClass::Interrupted => runs::TurnFailureClass::Interrupted,
    }
}

impl<E: Edge> Recorder<E> {
    /// The turn that carries one of `ids`, as the run's stream queued it.
    fn turn_of(&self, ids: &[String]) -> Option<u64> {
        let board = self.board.board();
        let run = board.run(&self.at.session, self.at.incarnation)?;
        run.state
            .turns
            .iter()
            .find(|open| open.message_ids.iter().any(|id| ids.contains(id)))
            .map(|open| open.turn)
    }

    /// Record `observation`; what is worth saying in the log, if anything.
    async fn say(&self, observation: ChildObservation) -> Option<String> {
        let facts = Facts::new(Arc::clone(&self.edge));
        let who = &self.who;
        let mut said = Vec::new();
        // A clear (owner 2026-11-15: clears captured, typed) is in the
        // session's record before the bind of the conversation after it,
        // keyed by that conversation as the hook keys it, so the two
        // reports of one clear are one fact.
        if let ChildObservation::Cleared {
            native_id: Some(native_id),
        } = &observation
        {
            let cleared =
                runs_application::Observation::Cleared(sessions::RecordConversationCleared {
                    native_session: native_id.clone(),
                    trigger: "clear".to_string(),
                    ..Default::default()
                });
            if let Err(error) = facts.observe(who, &cleared).await {
                said.push(format!("{}: not recorded: {error:?}", who.harp));
            }
        }
        let fact = match observation {
            ChildObservation::Started { native_id }
            | ChildObservation::Cleared {
                native_id: Some(native_id),
            } => Some(RunnerFact::EngineSessionBound(
                sessions::BindEngineSession {
                    transcript_path: self
                        .transcripts
                        .as_ref()
                        .map(|dir| format!("{dir}/{native_id}.jsonl"))
                        .unwrap_or_default(),
                    native_id,
                    engine_version: None,
                },
            )),
            ChildObservation::TurnStarted { message_ids } => self
                .turn_of(&message_ids)
                .map(|turn| RunnerFact::TurnStarted(runs::RecordTurnStarted { turn, message_ids })),
            ChildObservation::TurnEnded {
                message_ids,
                outcome,
            } => self.turn_of(&message_ids).map(|turn| match outcome {
                TurnOutcome::Answered { native_id, .. } => {
                    RunnerFact::TurnCompleted(runs::RecordTurnCompleted {
                        turn,
                        native_key: native_id.unwrap_or_default(),
                        answer_ref: String::new(),
                        exit_code: 0,
                        message_ids,
                        answer: String::new(),
                    })
                }
                TurnOutcome::Failed { class, detail, .. } => {
                    RunnerFact::TurnFailed(runs::RecordTurnFailed {
                        turn,
                        class: failure_class(class),
                        detail,
                        message_ids,
                    })
                }
                TurnOutcome::Cut { output, exited, .. } => {
                    RunnerFact::TurnCut(runs::RecordTurnCut {
                        turn,
                        message_ids,
                        output,
                        engine_exited: exited,
                    })
                }
            }),
            ChildObservation::Exited { exit, .. } => {
                let _ = facts
                    .record(
                        who,
                        RunnerFact::RunExited(runs::RecordRunExited {
                            code: exit.code.unwrap_or(-1),
                            signal: exit.signal.unwrap_or(0),
                            diagnosis: Default::default(),
                        }),
                    )
                    .await;
                said.push(format!("{}: exited {exit:?}", who.harp));
                None
            }
            ChildObservation::InterruptAnswered { .. } | ChildObservation::Cleared { .. } => None,
        };
        if let Some(fact) = fact {
            if let Err(error) = facts.record(who, fact).await {
                said.push(format!("{}: not recorded: {error:?}", who.harp));
            }
        }
        (!said.is_empty()).then(|| said.join("\n"))
    }
}

impl<E: Edge + 'static> Recording for Recorder<E> {
    fn record(&self, observation: ChildObservation) -> BoxFuture<'_, Option<String>> {
        Box::pin(self.say(observation))
    }
}
