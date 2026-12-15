//! A rejection and its typed refusal, both ways.

use angzarr_embedded::markup::{Failed, TypedRefusal};

use super::*;
use crate::{
    EnqueueRunRefuses, LaunchRefusals, NoPrompt, QueueTurnRefuses, Refusal, RequestStop,
    RunRejection, UnknownEngine, UntrustedProjectSettings,
};

/// One refusal message of every rejection, with the rejection it must read
/// back as: the table of the domain.
fn table() -> Vec<(TypedRefusal, RunRejection)> {
    vec![
        (
            TypedRefusal::of(&AlreadyEnqueued {}),
            RunRejection::AlreadyEnqueued,
        ),
        (TypedRefusal::of(&NoRun {}), RunRejection::NoRun),
        (
            TypedRefusal::of(&StoppedBeforeEnqueue {}),
            RunRejection::StoppedBeforeEnqueue,
        ),
        (
            TypedRefusal::of(&TurnInFlight { turn: 7 }),
            RunRejection::TurnInFlight { turn: 7 },
        ),
        (TypedRefusal::of(&RunIsEnded {}), RunRejection::Ended),
        (
            TypedRefusal::of(&NotItsStream {}),
            RunRejection::NotItsStream,
        ),
        (
            TypedRefusal::of(&NoCredential {
                engine: "claude-code".to_string(),
                variables: "A, B".to_string(),
            }),
            RunRejection::NoCredential {
                engine: "claude-code".to_string(),
                variables: "A, B".to_string(),
            },
        ),
        (
            TypedRefusal::of(&FileOnlyCredential {
                engine: "claude-code".to_string(),
                variables: "A, B".to_string(),
            }),
            RunRejection::FileOnlyCredential {
                engine: "claude-code".to_string(),
                variables: "A, B".to_string(),
            },
        ),
        (TypedRefusal::of(&NoPrompt {}), RunRejection::NoPrompt),
        (
            TypedRefusal::of(&UntrustedProjectSettings {
                paths: "engines.claude-code.command".to_string(),
            }),
            RunRejection::UntrustedProjectSettings {
                paths: "engines.claude-code.command".to_string(),
            },
        ),
        (
            TypedRefusal::of(&UnknownEngine {
                name: "bogus".to_string(),
                known: "claude-code".to_string(),
            }),
            RunRejection::UnknownEngine {
                name: "bogus".to_string(),
                known: "claude-code".to_string(),
            },
        ),
        (
            TypedRefusal::of(&LaunchRefusals {
                no_prompt: vec![NoPrompt {}],
                unknown_engine: vec![UnknownEngine {
                    name: "bogus".to_string(),
                    known: "claude-code".to_string(),
                }],
                no_credential: Vec::new(),
                file_only_credential: Vec::new(),
                fatal_findings: 1,
                findings: Vec::new(),
                untrusted_project_settings: Vec::new(),
            }),
            RunRejection::LaunchRefused {
                refusals: vec![
                    RunRejection::NoPrompt,
                    RunRejection::UnknownEngine {
                        name: "bogus".to_string(),
                        known: "claude-code".to_string(),
                    },
                ],
                fatal_findings: 1,
                findings: Vec::new(),
            },
        ),
    ]
    .into_iter()
    .chain(credential_table())
    .collect()
}

/// The credentials' row of the table: both credential fields of the
/// aggregate read back, in their order.
fn credential_table() -> Vec<(TypedRefusal, RunRejection)> {
    vec![(
        TypedRefusal::of(&LaunchRefusals {
            no_prompt: Vec::new(),
            unknown_engine: Vec::new(),
            no_credential: vec![NoCredential {
                engine: "claude-code".to_string(),
                variables: "A, B".to_string(),
            }],
            file_only_credential: vec![FileOnlyCredential {
                engine: "opencode".to_string(),
                variables: "C".to_string(),
            }],
            fatal_findings: 0,
            findings: Vec::new(),
            untrusted_project_settings: vec![UntrustedProjectSettings {
                paths: "engines.opencode.command".to_string(),
            }],
        }),
        RunRejection::LaunchRefused {
            refusals: vec![
                RunRejection::NoCredential {
                    engine: "claude-code".to_string(),
                    variables: "A, B".to_string(),
                },
                RunRejection::FileOnlyCredential {
                    engine: "opencode".to_string(),
                    variables: "C".to_string(),
                },
                RunRejection::UntrustedProjectSettings {
                    paths: "engines.opencode.command".to_string(),
                },
            ],
            fatal_findings: 0,
            findings: Vec::new(),
        },
    )]
}

/// Each typed refusal message converts back to its rejection variant, including the
/// aggregate launch refusal.
#[test]
fn every_refusal_reads_back_as_its_rejection_by_its_type() {
    for (refusal, rejection) in table() {
        assert_eq!(RunRejection::try_from(&refusal), Ok(rejection));
    }
}

/// A message belonging to another type is reported as not ours rather than misread.
#[test]
fn a_message_that_is_no_refusal_of_ours_is_none_of_ours() {
    let other = TypedRefusal::of(&RequestStop {
        reason: String::new(),
        requester: None,
        cause: String::new(),
    });
    assert_eq!(RunRejection::try_from(&other), Err(NotOurs));
}

/// What `QueueTurn` refuses with for `rejection`.
fn queue_turn_refuses(rejection: RunRejection) -> Failed<QueueTurnRefuses> {
    refuse!(
        RunRejection,
        rejection,
        [Ended => RunIsEnded, TurnInFlight{turn} => TurnInFlight]
    )
}

/// A handler refusing with a rejection sends that rejection's message under the status
/// its message type declares.
#[test]
fn a_handler_refuses_with_the_message_of_the_rejection_under_its_declared_status() {
    let cases = [
        (
            RunRejection::Ended,
            TypedRefusal::of(&RunIsEnded {}),
            <RunIsEnded as Refusal>::REFUSAL_STATUS,
        ),
        (
            RunRejection::TurnInFlight { turn: 3 },
            TypedRefusal::of(&TurnInFlight { turn: 3 }),
            <TurnInFlight as Refusal>::REFUSAL_STATUS,
        ),
    ];
    for (rejection, message, declared) in cases {
        let Failed::Rejected(choice) = queue_turn_refuses(rejection) else {
            panic!("a refusal");
        };
        let sent = TypedRefusal::from(*choice);
        let status = crate::refusal_status_of(&sent.packed().type_url).expect("a declared status");
        assert_eq!(sent, message);
        assert_eq!(status, declared);
    }
}

/// A rejection the command declares no message for is a bug in the handler, not a
/// refusal.
#[test]
fn a_rejection_the_command_lists_no_message_for_is_the_handlers_bug() {
    assert!(matches!(
        queue_turn_refuses(RunRejection::AlreadyEnqueued),
        Failed::Bug(_)
    ));
}

/// An enqueue on a stream stopped before it is refused with the typed
/// stopped-before-enqueue message, under its declared status.
#[test]
fn the_enqueue_refuses_a_stopped_stream_with_its_message_under_its_status() {
    let Failed::Rejected(choice) = enqueue_refuses(RunRejection::StoppedBeforeEnqueue) else {
        panic!("a refusal");
    };
    let sent = TypedRefusal::from(*choice);
    let status = crate::refusal_status_of(&sent.packed().type_url).expect("a declared status");
    assert_eq!(sent, TypedRefusal::of(&StoppedBeforeEnqueue {}));
    assert_eq!(status, <StoppedBeforeEnqueue as Refusal>::REFUSAL_STATUS);
}

/// What `EnqueueRun` refuses with for `rejection`.
fn enqueue_refuses(rejection: RunRejection) -> Failed<EnqueueRunRefuses> {
    crate::aggregate::enqueue_refusal(rejection)
}

/// Enqueue treats a missing prompt or unknown engine as bad arguments and the
/// credential, trust and aggregate refusals as a failed precondition, each carrying its
/// own message.
#[test]
fn the_enqueue_refuses_each_pre_launch_check_with_its_message_under_its_status() {
    let invalid = <NotItsStream as Refusal>::REFUSAL_STATUS;
    let precondition = <NoCredential as Refusal>::REFUSAL_STATUS;
    assert_eq!(<NoPrompt as Refusal>::REFUSAL_STATUS, invalid);
    assert_eq!(<UnknownEngine as Refusal>::REFUSAL_STATUS, invalid);
    assert_eq!(<LaunchRefusals as Refusal>::REFUSAL_STATUS, precondition);
    let aggregate = RunRejection::LaunchRefused {
        refusals: vec![
            RunRejection::NoPrompt,
            RunRejection::FileOnlyCredential {
                engine: "e".to_string(),
                variables: "V".to_string(),
            },
        ],
        fatal_findings: 0,
        findings: Vec::new(),
    };
    let cases = [
        (RunRejection::NoPrompt, invalid),
        (
            RunRejection::UnknownEngine {
                name: "n".to_string(),
                known: "k".to_string(),
            },
            invalid,
        ),
        (
            RunRejection::NoCredential {
                engine: "e".to_string(),
                variables: "V".to_string(),
            },
            precondition,
        ),
        (
            RunRejection::FileOnlyCredential {
                engine: "e".to_string(),
                variables: "V".to_string(),
            },
            precondition,
        ),
        (aggregate, precondition),
    ];
    for (rejection, declared) in cases {
        let Failed::Rejected(choice) = enqueue_refuses(rejection.clone()) else {
            panic!("a refusal of {rejection:?}");
        };
        let sent = TypedRefusal::from(*choice);
        let status = crate::refusal_status_of(&sent.packed().type_url).expect("a declared status");
        assert_eq!(status, declared, "{rejection:?}");
        assert_eq!(RunRejection::try_from(&sent), Ok(rejection));
    }
}

/// The findings of an aggregate launch refusal cross the wire in order and read back as
/// they were.
#[test]
fn the_findings_of_an_aggregate_cross_the_wire_both_ways() {
    let rejection = RunRejection::LaunchRefused {
        refusals: Vec::new(),
        fatal_findings: 2,
        findings: vec![
            crate::LaunchFinding {
                text: "a".to_string(),
                remedy: "fix a".to_string(),
                finding: Default::default(),
            },
            crate::LaunchFinding {
                text: "b".to_string(),
                remedy: String::new(),
                finding: Default::default(),
            },
        ],
    };
    let Failed::Rejected(sent) = enqueue_refuses(rejection.clone()) else {
        panic!("not rejected");
    };
    let typed: TypedRefusal = (*sent).into();
    let message = typed.object::<LaunchRefusals>().expect("the aggregate");
    assert_eq!(message.findings.len(), 2);
    assert_eq!(message.findings[0].remedy, "fix a");
    assert_eq!(RunRejection::try_from(&typed), Ok(rejection));
}
