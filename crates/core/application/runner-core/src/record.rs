//! What a hosted child's facts are written as: the run's and session's facts
//! of what its engine said, whether the daemon hosts the child or a runner
//! does, so both write the same records under the same keys.

use run_ports::{ChildObservation, FailureClass, TurnOutcome};
use runs_application::{Observation, RunnerFact};

use crate::fact::Fact;

/// One record a fact is written as: the run's or session's own, or an
/// observation of the session.
#[derive(Clone, Debug, PartialEq)]
pub enum Written {
    Runner(RunnerFact),
    Observed(Observation),
    /// The run's record that messages were fed (`runs::turn_fed_key`): the
    /// turn is the page that queued them.
    Fed(runs::RecordTurnFed),
    /// The run's record that messages its engine only held were lost with it
    /// (`runs::HELD_LOST_ATTEMPT` keys it): they were never handed over.
    Unhanded(runs::RecordFeedRefused, u32),
}

/// The records `fact` is written as. `transcripts` is where the engine writes
/// its transcripts: a bind names the transcript of its conversation there.
pub fn written(fact: &Fact, transcripts: Option<&str>) -> Vec<Written> {
    let bound = |native_id: &str| {
        Written::Runner(RunnerFact::EngineSessionBound(
            sessions::BindEngineSession {
                transcript_path: transcripts
                    .map(|dir| format!("{dir}/{native_id}.jsonl"))
                    .unwrap_or_default(),
                native_id: native_id.to_string(),
            },
        ))
    };
    match fact {
        Fact::EngineSessionBound { native_id } => vec![bound(native_id)],
        // A clear is in the session's record before the bind of the
        // conversation after it, keyed by that conversation as the hook keys
        // it, so the two reports of one clear are one fact.
        Fact::ConversationCleared {
            native_id: Some(native_id),
        } => vec![
            Written::Observed(Observation::Cleared(runs::RecordConversationCleared {
                native_session: native_id.clone(),
                trigger: "clear".to_string(),
                ..Default::default()
            })),
            bound(native_id),
        ],
        // The turn's number is the run's to resolve from the messages it
        // queued.
        Fact::TurnStarted { message_ids } => vec![Written::Runner(RunnerFact::TurnStarted(
            runs::RecordTurnStarted {
                turn: 0,
                message_ids: message_ids.clone(),
            },
        ))],
        Fact::TurnEnded {
            message_ids,
            outcome,
        } => vec![Written::Runner(turn_ended(message_ids, outcome))],
        // The engine could not be started: the run ends as a failed launch,
        // with the diagnostic of why (its program named), as the daemon's own
        // spawn that failed records it.
        Fact::LaunchFailed { error } => vec![Written::Runner(RunnerFact::LaunchFailed(
            runs::RecordLaunchFailed {
                // Whether another try would fail alike (a program missing).
                deterministic: matches!(
                    error,
                    run_ports::ChildError::NotStarted {
                        deterministic: true,
                        ..
                    } | run_ports::ChildError::SessionMismatch { .. }
                ),
                detail: error.to_string(),
                diagnosis: runs_application::diagnosis_of_cause(error),
            },
        ))],
        Fact::RunExited { exit, detail } => vec![Written::Runner(RunnerFact::RunExited(
            runs::RecordRunExited {
                detail: detail.clone(),
                code: exit.code.unwrap_or(-1),
                signal: exit.signal.unwrap_or(0),
                diagnosis: Default::default(),
            },
        ))],
        Fact::HeldLost {
            cause,
            message_ids,
            ordinal,
        } => vec![Written::Unhanded(
            runs::RecordFeedRefused {
                turn: cause.sequence,
                message_ids: message_ids.clone(),
                held_lost: true,
            },
            *ordinal,
        )],
        Fact::TurnFed { cause, message_ids } => {
            vec![Written::Fed(runs::turn_fed(cause.sequence, message_ids))]
        }
        // The daemon records a clear handed before it tells the runner, for
        // as long as it hosts the clear's gate (design 4.2 moves it here).
        Fact::ConversationCleared { native_id: None }
        | Fact::ClearHanded { .. }
        | Fact::RunnerStarted { .. }
        | Fact::AgentRestarted { .. }
        | Fact::AgentCrashLoop { .. }
        | Fact::GraceWarned
        | Fact::ReadyToDie
        | Fact::AgentKilled { .. } => Vec::new(),
    }
}

fn turn_ended(message_ids: &[String], outcome: &TurnOutcome) -> RunnerFact {
    use runs::{
        RecordTurnConcludedCompleted as Completed, RecordTurnConcludedCut as Cut,
        RecordTurnConcludedFailed as Failed, RecordTurnConcludedOutcome as Outcome,
    };
    RunnerFact::TurnConcluded(runs::RecordTurnConcluded {
        turn: 0,
        message_ids: message_ids.to_vec(),
        outcome: match outcome {
            TurnOutcome::Answered { native_id, .. } => Outcome::Completed(Completed {
                native_key: native_id.clone().unwrap_or_default(),
                answer: String::new(),
            }),
            TurnOutcome::Failed { class, detail, .. } => Outcome::Failed(Failed {
                class: failure_class(*class),
                detail: detail.clone(),
            }),
            TurnOutcome::Cut { output, exited, .. } => Outcome::Cut(Cut {
                output: output.clone(),
                engine_exited: *exited,
            }),
        },
    })
}

fn failure_class(class: FailureClass) -> runs::TurnFailureClass {
    match class {
        FailureClass::RateLimited => runs::TurnFailureClass::RateLimited,
        FailureClass::CredentialRefused => runs::TurnFailureClass::CredentialRefused,
        FailureClass::EngineError => runs::TurnFailureClass::EngineError,
        FailureClass::Interrupted => runs::TurnFailureClass::Interrupted,
    }
}

/// `fact` as it is recorded once the engine's session is verified: the
/// engine's report of its session ([`Fact::EngineSessionBound`]) names the id
/// that was set or resumed (`expected`), or it is the run's failed launch,
/// coded, and nothing is bound. A session `expected` names none (an engine
/// that names its own) is bound as it reports. Any other fact is as it is: a
/// clear's new conversation is the engine's own rotation, not a start.
pub fn verified(expected: Option<&str>, fact: Fact) -> Fact {
    match (expected, fact) {
        (Some(expected), Fact::EngineSessionBound { native_id }) if native_id != expected => {
            Fact::LaunchFailed {
                error: run_ports::ChildError::SessionMismatch {
                    expected: expected.to_string(),
                    named: native_id,
                },
            }
        }
        (_, fact) => fact,
    }
}

/// The fact of what the engine said, as one that hosts no restart policy
/// writes it: an exit is the run's end. An interrupt's answer is none.
pub fn fact_of(observation: ChildObservation) -> Option<Fact> {
    match observation {
        ChildObservation::Started { native_id } => Some(Fact::EngineSessionBound { native_id }),
        ChildObservation::Cleared { native_id } => Some(Fact::ConversationCleared { native_id }),
        ChildObservation::TurnStarted { message_ids } => Some(Fact::TurnStarted { message_ids }),
        ChildObservation::TurnEnded {
            message_ids,
            outcome,
        } => Some(Fact::TurnEnded {
            message_ids,
            outcome,
        }),
        ChildObservation::InterruptAnswered { .. }
        | ChildObservation::LimitReached { .. }
        | ChildObservation::Said { .. } => None,
        ChildObservation::Exited { exit, detail } => Some(Fact::RunExited { exit, detail }),
    }
}

#[cfg(test)]
#[path = "record.test.rs"]
mod tests;
