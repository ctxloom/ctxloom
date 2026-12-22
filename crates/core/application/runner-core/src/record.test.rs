//! What a hosted child's facts are written as: one mapping, whether the
//! daemon hosts the child or a runner does.

use run_ports::{ChildObservation, Exit, FailureClass, TurnOutcome};
use runs_application::{Observation, RunnerFact};

use crate::{fact_of, written, Cause, Fact, Written};

fn ids(of: &[&str]) -> Vec<String> {
    of.iter().map(|id| id.to_string()).collect()
}

fn bound(native_id: &str, transcript_path: &str) -> Written {
    Written::Runner(RunnerFact::EngineSessionBound(
        sessions::BindEngineSession {
            native_id: native_id.to_string(),
            transcript_path: transcript_path.to_string(),
            engine_version: None,
        },
    ))
}

/// The engine naming its conversation is written as the session's bind, with the transcript path
/// named after it where the engine writes one and empty where it does not.
#[test]
fn a_bound_conversation_is_the_sessions_bind_of_its_transcript() {
    let fact = Fact::EngineSessionBound {
        native_id: "n1".to_string(),
    };
    assert_eq!(written(&fact, Some("/t")), [bound("n1", "/t/n1.jsonl")]);
    assert_eq!(written(&fact, None), [bound("n1", "")]);
}

/// A clear is written as the session's cleared-conversation record keyed by the conversation after
/// it, then that conversation's bind; a clear naming no conversation writes nothing.
#[test]
fn a_clear_is_recorded_then_the_bind_of_the_conversation_after_it() {
    let cleared = Fact::ConversationCleared {
        native_id: Some("n2".to_string()),
    };
    assert_eq!(
        written(&cleared, Some("/t")),
        [
            Written::Observed(Observation::Cleared(runs::RecordConversationCleared {
                native_session: "n2".to_string(),
                trigger: "clear".to_string(),
                ..Default::default()
            })),
            bound("n2", "/t/n2.jsonl"),
        ]
    );
    let unnamed = Fact::ConversationCleared { native_id: None };
    assert_eq!(written(&unnamed, Some("/t")), []);
}

/// A turn's start and each kind of end (answered, failed, cut) are written as the run's own
/// records, with the turn number left for the run to resolve from the messages it queued.
#[test]
fn a_turns_start_and_end_are_the_runs() {
    let started = Fact::TurnStarted {
        message_ids: ids(&["m1"]),
    };
    assert_eq!(
        written(&started, None),
        [Written::Runner(RunnerFact::TurnStarted(
            runs::RecordTurnStarted {
                turn: 0,
                message_ids: ids(&["m1"]),
            }
        ))]
    );
    let answered = Fact::TurnEnded {
        message_ids: ids(&["m1"]),
        outcome: TurnOutcome::Answered {
            native_id: Some("n1".to_string()),
            answer: "said".to_string(),
        },
    };
    assert_eq!(
        written(&answered, None),
        [Written::Runner(RunnerFact::TurnConcluded(
            runs::RecordTurnConcluded {
                turn: 0,
                message_ids: ids(&["m1"]),
                outcome: runs::RecordTurnConcludedOutcome::Completed(
                    runs::RecordTurnConcludedCompleted {
                        native_key: "n1".to_string(),
                        answer: String::new(),
                    }
                ),
            }
        ))]
    );
    let failed = Fact::TurnEnded {
        message_ids: ids(&["m1"]),
        outcome: TurnOutcome::Failed {
            class: FailureClass::RateLimited,
            detail: "slow down".to_string(),
            native_id: None,
        },
    };
    assert_eq!(
        written(&failed, None),
        [Written::Runner(RunnerFact::TurnConcluded(
            runs::RecordTurnConcluded {
                turn: 0,
                message_ids: ids(&["m1"]),
                outcome: runs::RecordTurnConcludedOutcome::Failed(
                    runs::RecordTurnConcludedFailed {
                        class: runs::TurnFailureClass::RateLimited,
                        detail: "slow down".to_string(),
                    }
                ),
            }
        ))]
    );
    let cut = Fact::TurnEnded {
        message_ids: ids(&["m1"]),
        outcome: TurnOutcome::Cut {
            output: "half".to_string(),
            exited: true,
            native_id: None,
        },
    };
    assert_eq!(
        written(&cut, None),
        [Written::Runner(RunnerFact::TurnConcluded(
            runs::RecordTurnConcluded {
                turn: 0,
                message_ids: ids(&["m1"]),
                outcome: runs::RecordTurnConcludedOutcome::Cut(runs::RecordTurnConcludedCut {
                    output: "half".to_string(),
                    engine_exited: true,
                }),
            }
        ))]
    );
}

/// A message the runner fed is written as the run's fed record, naming the page that queued it, so
/// the daemon's buffer drops it as it would its own.
#[test]
fn a_fed_message_is_the_runs_fed_record_of_its_queueing_page() {
    let fact = Fact::TurnFed {
        cause: Cause {
            stream: "runs/run-1".to_string(),
            sequence: 4,
        },
        message_ids: ids(&["m2"]),
    };

    assert_eq!(
        written(&fact, None),
        [Written::Fed(runs::RecordTurnFed {
            turn: 4,
            message_ids: ids(&["m2"]),
        })]
    );
}

/// Every engine failure class maps to the run's failure class of the same name.
#[test]
fn each_failure_class_is_the_runs_of_its_name() {
    let classes = [
        (
            FailureClass::RateLimited,
            runs::TurnFailureClass::RateLimited,
        ),
        (
            FailureClass::CredentialRefused,
            runs::TurnFailureClass::CredentialRefused,
        ),
        (
            FailureClass::EngineError,
            runs::TurnFailureClass::EngineError,
        ),
        (
            FailureClass::Interrupted,
            runs::TurnFailureClass::Interrupted,
        ),
    ];
    for (class, recorded) in classes {
        let fact = Fact::TurnEnded {
            message_ids: Vec::new(),
            outcome: TurnOutcome::Failed {
                class,
                detail: String::new(),
                native_id: None,
            },
        };
        let records = written(&fact, None);
        let [Written::Runner(RunnerFact::TurnConcluded(concluded))] = records.as_slice() else {
            panic!("{class:?} is no concluded turn");
        };
        let runs::RecordTurnConcludedOutcome::Failed(failed) = &concluded.outcome else {
            panic!("{class:?} is no failed turn");
        };
        assert_eq!(failed.class, recorded, "{class:?}");
    }
}

/// An engine exit with a signal and no code is recorded as code -1, and one with a code and no
/// signal as signal 0.
#[test]
fn an_exit_is_the_runs_with_what_it_lacks_filled() {
    let signalled = Fact::RunExited {
        exit: Exit {
            code: None,
            signal: Some(9),
        },
        detail: String::new(),
    };
    let coded = Fact::RunExited {
        exit: Exit {
            code: Some(3),
            signal: None,
        },
        detail: String::new(),
    };
    let exited = |code, signal| {
        Written::Runner(RunnerFact::RunExited(runs::RecordRunExited {
            detail: String::new(),
            code,
            signal,
            diagnosis: Default::default(),
        }))
    };
    assert_eq!(written(&signalled, None), [exited(-1, 9)]);
    assert_eq!(written(&coded, None), [exited(3, 0)]);
}

/// Each engine observation maps to the runner fact it stands for; an interrupt's answer is no fact.
#[test]
fn what_the_engine_says_is_its_fact() {
    let exit = Exit {
        code: Some(0),
        signal: None,
    };
    let outcome = TurnOutcome::Answered {
        native_id: None,
        answer: String::new(),
    };
    let cases = [
        (
            ChildObservation::Started {
                native_id: "n".to_string(),
            },
            Some(Fact::EngineSessionBound {
                native_id: "n".to_string(),
            }),
        ),
        (
            ChildObservation::Cleared { native_id: None },
            Some(Fact::ConversationCleared { native_id: None }),
        ),
        (
            ChildObservation::TurnStarted {
                message_ids: ids(&["m"]),
            },
            Some(Fact::TurnStarted {
                message_ids: ids(&["m"]),
            }),
        ),
        (
            ChildObservation::TurnEnded {
                message_ids: ids(&["m"]),
                outcome: outcome.clone(),
            },
            Some(Fact::TurnEnded {
                message_ids: ids(&["m"]),
                outcome,
            }),
        ),
        (ChildObservation::InterruptAnswered { accepted: true }, None),
        (
            ChildObservation::Exited {
                exit,
                detail: "bye".to_string(),
            },
            Some(Fact::RunExited {
                exit,
                detail: "bye".to_string(),
            }),
        ),
    ];
    for (observation, fact) in cases {
        assert_eq!(fact_of(observation.clone()), fact, "{observation:?}");
    }
}

/// The type URL of what `record` writes.
fn url_of(record: &Written) -> String {
    match record {
        Written::Runner(fact) => fact.type_url(),
        Written::Fed(_) => runs_application::message_url::<runs::RecordTurnFed>(),
        Written::Unhanded(..) => runs_application::message_url::<runs::RecordFeedRefused>(),
        Written::Observed(Observation::Cleared(_)) => {
            runs_application::message_url::<runs::RecordConversationCleared>()
        }
        Written::Observed(other) => panic!("an observation this test does not name: {other:?}"),
    }
}

/// Every record a runner fact is written as is a type the runner gate lets a runner record, so a
/// runner-hosted child's facts are never refused at its own gate.
#[test]
fn every_record_a_runners_fact_is_written_as_is_on_the_runners_list() {
    let exit = Exit {
        code: Some(0),
        signal: None,
    };
    let facts = [
        Fact::EngineSessionBound {
            native_id: "n1".to_string(),
        },
        Fact::ConversationCleared {
            native_id: Some("n2".to_string()),
        },
        Fact::TurnStarted {
            message_ids: ids(&["m1"]),
        },
        Fact::TurnEnded {
            message_ids: ids(&["m1"]),
            outcome: TurnOutcome::Answered {
                native_id: None,
                answer: String::new(),
            },
        },
        Fact::TurnEnded {
            message_ids: ids(&["m1"]),
            outcome: TurnOutcome::Failed {
                class: FailureClass::EngineError,
                detail: String::new(),
                native_id: None,
            },
        },
        Fact::TurnEnded {
            message_ids: ids(&["m1"]),
            outcome: TurnOutcome::Cut {
                output: String::new(),
                exited: false,
                native_id: None,
            },
        },
        Fact::RunExited {
            exit,
            detail: String::new(),
        },
        Fact::TurnFed {
            cause: Cause {
                stream: "runs/r".to_string(),
                sequence: 1,
            },
            message_ids: ids(&["m1"]),
        },
    ];
    let listed = runs_application::runner_fact_urls();
    for fact in &facts {
        for record in written(fact, None) {
            let url = url_of(&record);
            assert!(listed.contains(&url), "{url}, written for {fact:?}");
        }
    }
}

/// An engine that could not be started ends the run as a failed launch: the fact keeps the
/// diagnostic of why (the program it could not start), so the run's end says it.
#[test]
fn an_engine_that_could_not_start_is_the_runs_failed_launch() {
    let error = run_ports::ChildError::NotStarted {
        program: "claude".to_string(),
        deterministic: true,
        ext_err_txt: "not found".to_string(),
    };
    let detail = error.to_string();
    let writes = written(&Fact::LaunchFailed { error }, None);
    let [Written::Runner(RunnerFact::LaunchFailed(failed))] = writes.as_slice() else {
        panic!("one launch failure");
    };
    assert_eq!(failed.detail, detail);
    assert!(
        failed.deterministic,
        "a missing program fails alike each time"
    );
    assert!(failed.detail.contains("claude"), "{}", failed.detail);
    assert_eq!(failed.diagnosis.code, "run-ports-child-not-started");
}

/// An engine's report that names the id that was set is the bind, and the engine's own naming
/// (none was set) is the bind too.
#[test]
fn a_report_naming_the_id_that_was_set_is_bound() {
    let bound = Fact::EngineSessionBound {
        native_id: "X".to_string(),
    };
    assert_eq!(crate::verified(Some("X"), bound.clone()), bound);
    assert_eq!(crate::verified(None, bound.clone()), bound);
}

/// A report naming another id than the one set is never bound: it is the run's failed launch,
/// coded, and the fact written is that failure alone.
#[test]
fn a_report_naming_another_id_is_a_failed_launch_and_never_a_bind() {
    let named = Fact::EngineSessionBound {
        native_id: "Y".to_string(),
    };
    let fact = crate::verified(Some("X"), named);
    assert_eq!(
        fact,
        Fact::LaunchFailed {
            error: run_ports::ChildError::SessionMismatch {
                expected: "X".to_string(),
                named: "Y".to_string(),
            }
        }
    );
    let writes = written(&fact, None);
    let [Written::Runner(RunnerFact::LaunchFailed(failed))] = writes.as_slice() else {
        panic!("one launch failure, no bind: {writes:?}");
    };
    assert!(failed.deterministic, "the same start names the same id");
    assert_eq!(failed.diagnosis.code, "run-ports-child-session-mismatch");
}

/// A clear's rotation is the engine's own new conversation, not a start: it is not held to the
/// id set at the start.
#[test]
fn a_clears_new_conversation_is_not_held_to_the_start_id() {
    let cleared = Fact::ConversationCleared {
        native_id: Some("Z".to_string()),
    };
    assert_eq!(crate::verified(Some("X"), cleared.clone()), cleared);
}
