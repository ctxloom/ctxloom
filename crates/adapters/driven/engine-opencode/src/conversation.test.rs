//! The conversation, told what opencode answered in the order the spike
//! saw it (opencode 1.18.4 over ACP, 2026-11-10): the races are forced by
//! WHERE in that order a message is sent, never by time.

use agent_feed_port::{ChildMessage, FeedError, MessageDelivery, Queued};
use run_ports::{ChildObservation, Exit, FailureClass, TurnOutcome};

use crate::conversation::{Act, Conversation, Heard, Opening, Stop};

fn message(id: &str, text: &str) -> ChildMessage {
    ChildMessage::new(id, text)
}

fn opening(model: &str, resume: Option<&str>) -> Opening {
    Opening {
        cwd: "/work".to_string(),
        model: model.to_string(),
        resume: resume.map(String::from),
    }
}

/// A conversation opened on session `S1` with no model, and nothing asked.
fn opened() -> Conversation {
    let (mut conversation, acts) = Conversation::new(opening("", None));
    assert_eq!(acts, vec![Act::Initialize]);
    conversation.hear(Heard::Initialized(Ok(())));
    let (seen, acts) = conversation.hear(Heard::SessionReady(Ok("S1".to_string())));
    assert_eq!(
        seen,
        vec![ChildObservation::Started {
            native_id: "S1".to_string()
        }]
    );
    assert!(acts.is_empty());
    conversation
}

fn prompt(key: u64, session: &str, ids: &[&str], text: &str) -> Act {
    Act::Prompt {
        key,
        session: session.to_string(),
        ids: ids.iter().map(|i| i.to_string()).collect(),
        text: text.to_string(),
    }
}

fn said(conversation: &mut Conversation, message_id: &str, text: &str) {
    let heard = conversation.hear(Heard::Said {
        message_id: Some(message_id.to_string()),
        text: text.to_string(),
    });
    assert_eq!(heard, (Vec::new(), Vec::new()));
}

fn answered(ids: &[&str], answer: &str, native: &str) -> ChildObservation {
    ChildObservation::TurnEnded {
        message_ids: ids.iter().map(|i| i.to_string()).collect(),
        outcome: TurnOutcome::Answered {
            answer: answer.to_string(),
            native_id: Some(native.to_string()),
        },
    }
}

fn cancelled(ids: &[&str], native: &str) -> ChildObservation {
    ChildObservation::TurnEnded {
        message_ids: ids.iter().map(|i| i.to_string()).collect(),
        outcome: TurnOutcome::Cut {
            native_id: Some(native.to_string()),
            output: String::new(),
            exited: false,
        },
    }
}

fn end_turn(key: u64) -> Heard {
    Heard::Answered {
        key,
        stop: Ok(Stop::EndTurn),
    }
}

/// A new conversation initializes the agent, makes a session, sets its model, and only then reports started and asks the prompt that arrived early.
#[test]
fn an_opening_initializes_makes_a_session_and_sets_its_model() {
    let (mut conversation, acts) = Conversation::new(opening("opencode/big-pickle", None));
    assert_eq!(acts, vec![Act::Initialize]);
    // A message before the child is up waits for it.
    assert_eq!(
        conversation
            .send(message("m-1", "early"), MessageDelivery::Wake)
            .unwrap(),
        (Queued::Held, Vec::new())
    );
    assert_eq!(
        conversation.hear(Heard::Initialized(Ok(()))),
        (
            Vec::new(),
            vec![Act::NewSession {
                cwd: "/work".to_string()
            }]
        )
    );
    assert_eq!(
        conversation.hear(Heard::SessionReady(Ok("ses_1".to_string()))),
        (
            Vec::new(),
            vec![Act::SetModel {
                session: "ses_1".to_string(),
                model: "opencode/big-pickle".to_string()
            }]
        )
    );
    assert_eq!(
        conversation.hear(Heard::ModelSet(Ok(()))),
        (
            vec![ChildObservation::Started {
                native_id: "ses_1".to_string()
            }],
            vec![prompt(1, "ses_1", &["m-1"], "early")]
        )
    );
}

/// A resumed child loads its old session and discards the history replayed during the load, so only fresh text becomes the answer.
#[test]
fn a_resumed_child_loads_its_session_and_ignores_the_replay() {
    let (mut conversation, _) = Conversation::new(opening("", Some("ses_old")));
    assert_eq!(
        conversation.hear(Heard::Initialized(Ok(()))).1,
        vec![Act::LoadSession {
            session: "ses_old".to_string(),
            cwd: "/work".to_string()
        }]
    );
    // `session/load` replays the history as updates before it answers.
    said(&mut conversation, "msg_old", "from before");
    assert_eq!(
        conversation
            .hear(Heard::SessionReady(Ok("ses_old".to_string())))
            .0,
        vec![ChildObservation::Started {
            native_id: "ses_old".to_string()
        }]
    );
    conversation
        .send(message("m-1", "again"), MessageDelivery::Wake)
        .unwrap();
    said(&mut conversation, "msg_new", "fresh");
    assert_eq!(
        conversation.hear(end_turn(1)).0,
        vec![answered(&["m-1"], "fresh", "ses_old")]
    );
}

/// When the opening fails (for example an unknown model) the input is closed, later messages are refused, and the exit detail carries the failure.
#[test]
fn an_opening_that_fails_ends_the_input_and_the_exit_says_why() {
    let (mut conversation, _) = Conversation::new(opening("nope/model", None));
    conversation.hear(Heard::Initialized(Ok(())));
    conversation.hear(Heard::SessionReady(Ok("ses_1".to_string())));
    assert_eq!(
        conversation.hear(Heard::ModelSet(Err("Model not found".to_string()))),
        (Vec::new(), vec![Act::CloseInput])
    );
    assert_eq!(
        conversation.send(message("m-1", "x"), MessageDelivery::Wake),
        Err(FeedError::Closed)
    );
    let exit = Exit {
        code: Some(0),
        signal: None,
    };
    assert_eq!(
        conversation.exited(exit, String::new()),
        vec![ChildObservation::Exited {
            exit,
            detail: "Model not found".to_string()
        }]
    );
}

/// When the child wrote stderr, that text, not the opening failure, is the exit detail.
#[test]
fn stderr_is_the_exit_detail_over_the_failure() {
    let (mut conversation, _) = Conversation::new(opening("", None));
    conversation.hear(Heard::Initialized(Err("bad version".to_string())));
    let exit = Exit {
        code: Some(1),
        signal: None,
    };
    assert_eq!(
        conversation.exited(exit, "it broke".to_string()),
        vec![ChildObservation::Exited {
            exit,
            detail: "it broke".to_string()
        }]
    );
}

/// A turn's answer is the text of its last agent message only, and the next turn starts with none of the previous turn's text.
#[test]
fn the_answer_is_the_turns_last_agent_message() {
    let mut conversation = opened();
    assert_eq!(
        conversation
            .send(message("m-1", "use a tool"), MessageDelivery::Wake)
            .unwrap(),
        (
            Queued::Written,
            vec![prompt(1, "S1", &["m-1"], "use a tool")]
        )
    );
    said(&mut conversation, "msg_a", "I will run ");
    said(&mut conversation, "msg_a", "it.");
    said(&mut conversation, "msg_b", "m");
    said(&mut conversation, "msg_b", "ango");
    assert_eq!(
        conversation.hear(end_turn(1)),
        (vec![answered(&["m-1"], "mango", "S1")], Vec::new())
    );
    // The next turn starts with no text of the last.
    conversation
        .send(message("m-2", "quiet"), MessageDelivery::Wake)
        .unwrap();
    assert_eq!(
        conversation.hear(end_turn(2)).0,
        vec![answered(&["m-2"], "", "S1")]
    );
}

/// A wake sent while a turn runs is held and asked as its own prompt once the running turn replies.
#[test]
fn a_wake_mid_turn_is_held_and_asked_when_the_turn_replies() {
    let mut conversation = opened();
    conversation
        .send(message("m-1", "long"), MessageDelivery::Wake)
        .unwrap();
    assert_eq!(
        conversation
            .send(message("m-2", "next"), MessageDelivery::Wake)
            .unwrap(),
        (Queued::Held, Vec::new())
    );
    said(&mut conversation, "msg_a", "done");
    assert_eq!(
        conversation.hear(end_turn(1)),
        (
            vec![answered(&["m-1"], "done", "S1")],
            vec![prompt(2, "S1", &["m-2"], "next")]
        )
    );
}

/// A resent message id is dropped whatever its delivery, so the agent's LLM is never fed the same message twice, while a new id is still taken.
#[test]
fn a_message_id_the_conversation_already_took_is_dropped() {
    let mut conversation = opened();
    conversation
        .send(message("m-1", "long"), MessageDelivery::Wake)
        .unwrap();
    for delivery in [
        MessageDelivery::Wake,
        MessageDelivery::Steer,
        MessageDelivery::Interrupt,
    ] {
        assert_eq!(
            conversation.send(message("m-1", "long"), delivery).unwrap(),
            (Queued::Already, Vec::new()),
            "{delivery:?}"
        );
    }
    assert_eq!(
        conversation
            .send(message("m-2", "next"), MessageDelivery::Wake)
            .unwrap(),
        (Queued::Held, Vec::new()),
        "a new id is still taken"
    );
}

/// What the adapter declares is what its conversation takes with a turn in flight, and the other way
/// round: a declared delivery is never refused, and an undeclared one is (the send lowers it first, so the adapter never guesses a kind).
#[test]
fn every_delivery_is_declared_exactly_when_the_conversation_takes_it() {
    use run_ports::ChildEngine;
    let declared = crate::Opencode::default().deliveries();
    for delivery in [
        MessageDelivery::Wake,
        MessageDelivery::Steer,
        MessageDelivery::Urgent,
        MessageDelivery::Interrupt,
    ] {
        let mut conversation = opened();
        conversation
            .send(message("m-1", "go"), MessageDelivery::Wake)
            .unwrap();
        let sent = conversation.send(message("m-x", "now"), delivery);
        assert_eq!(
            declared.contains(&delivery),
            !matches!(sent, Err(FeedError::DeliveryUnsupported { .. })),
            "{delivery:?}: {sent:?}"
        );
    }
}

/// opencode cannot end a turn without killing its work, so an urgent delivery is refused instead of weakened, and later messages work normally.
#[test]
fn an_urgent_is_refused_and_nothing_is_asked() {
    let mut conversation = opened();
    assert_eq!(
        conversation.send(message("u-1", "stop writing"), MessageDelivery::Urgent),
        Err(FeedError::DeliveryUnsupported { delivery: "urgent" })
    );
    assert_eq!(
        conversation
            .send(message("m-1", "now"), MessageDelivery::Wake)
            .unwrap(),
        (Queued::Written, vec![prompt(1, "S1", &["m-1"], "now")])
    );
}

/// A steer sent mid-turn is asked at once and joins the turn in flight; each prompt then reports its own messages' end and the held wake follows.
#[test]
fn a_steer_mid_turn_joins_it_and_each_prompt_ends_its_own_messages() {
    let mut conversation = opened();
    conversation
        .send(message("m-1", "sleep 10"), MessageDelivery::Wake)
        .unwrap();
    conversation
        .send(message("m-2", "held"), MessageDelivery::Wake)
        .unwrap();
    assert_eq!(
        conversation
            .send(message("m-3", "mango"), MessageDelivery::Steer)
            .unwrap(),
        (Queued::Written, vec![prompt(2, "S1", &["m-3"], "mango")])
    );
    said(&mut conversation, "msg_b", "mango");
    assert_eq!(
        conversation.hear(end_turn(1)),
        (vec![answered(&["m-1"], "mango", "S1")], Vec::new())
    );
    assert_eq!(
        conversation.hear(end_turn(2)),
        (
            vec![answered(&["m-3"], "mango", "S1")],
            vec![prompt(3, "S1", &["m-2"], "held")]
        )
    );
}

/// An interrupt cancels the running turn once, queues interrupting messages ahead of held ones, and asks them in order as each cancel lands.
#[test]
fn an_interrupt_cancels_and_is_held_first_and_asked_when_the_cancel_lands() {
    let mut conversation = opened();
    conversation
        .send(message("m-1", "sleep 25"), MessageDelivery::Wake)
        .unwrap();
    conversation
        .send(message("m-2", "held"), MessageDelivery::Wake)
        .unwrap();
    assert_eq!(
        conversation
            .send(message("m-3", "first"), MessageDelivery::Interrupt)
            .unwrap(),
        (
            Queued::Interrupting,
            vec![Act::Cancel {
                session: "S1".to_string()
            }]
        )
    );
    // The cancel is asked once per turn; a later interrupt goes after the first.
    assert_eq!(
        conversation
            .send(message("m-4", "second"), MessageDelivery::Interrupt)
            .unwrap(),
        (Queued::Interrupting, Vec::new())
    );
    assert_eq!(conversation.interrupt().unwrap(), (false, Vec::new()));
    assert_eq!(
        conversation.hear(Heard::Answered {
            key: 1,
            stop: Ok(Stop::Cancelled)
        }),
        (
            vec![
                ChildObservation::InterruptAnswered { accepted: true },
                cancelled(&["m-1"], "S1"),
            ],
            vec![prompt(2, "S1", &["m-3"], "first")]
        )
    );
    // The cancel is over: a new turn may be interrupted again.
    assert_eq!(
        conversation.hear(end_turn(2)).1,
        vec![prompt(3, "S1", &["m-4"], "second")]
    );
    assert_eq!(
        conversation.hear(end_turn(3)).1,
        vec![prompt(4, "S1", &["m-2"], "held")]
    );
    assert!(conversation.interrupt().unwrap().0);
}

/// A steer sent after a cancel was asked waits for the cancel instead of joining the dying turn.
#[test]
fn a_steer_after_a_hard_stop_is_held_first_and_asked_when_the_cancel_lands() {
    let mut conversation = opened();
    conversation
        .send(message("m-1", "sleep 25"), MessageDelivery::Wake)
        .unwrap();
    assert!(conversation.interrupt().unwrap().0);
    assert_eq!(
        conversation
            .send(message("m-3", "first"), MessageDelivery::Steer)
            .unwrap(),
        (Queued::Interrupting, Vec::new())
    );
}

/// If the turn ends before the cancel takes effect, the interrupt is reported as not accepted.
#[test]
fn a_cancel_the_turn_outran_is_said_refused() {
    let mut conversation = opened();
    conversation
        .send(message("m-1", "quick"), MessageDelivery::Wake)
        .unwrap();
    conversation.interrupt().unwrap();
    assert_eq!(
        conversation.hear(end_turn(1)).0,
        vec![
            ChildObservation::InterruptAnswered { accepted: false },
            answered(&["m-1"], "", "S1"),
        ]
    );
}

/// Interrupting an idle or still-opening conversation asks for nothing and reports nothing to cancel.
#[test]
fn an_interrupt_with_no_turn_asks_nothing() {
    let mut conversation = opened();
    assert_eq!(conversation.interrupt().unwrap(), (false, Vec::new()));
    let (mut opening, _) = Conversation::new(opening("", None));
    assert_eq!(opening.interrupt().unwrap(), (false, Vec::new()));
}

/// A clear makes a new session; messages sent meanwhile wait for it, the steer first, and run on the new session id.
#[test]
fn a_clear_makes_a_new_session_and_is_the_rotation() {
    let mut conversation = opened();
    assert_eq!(
        conversation.clear().unwrap(),
        (
            Queued::Written,
            vec![Act::NewSession {
                cwd: "/work".to_string()
            }]
        )
    );
    // What follows a clear waits for it, a steer too.
    assert_eq!(
        conversation
            .send(message("m-1", "recall"), MessageDelivery::Wake)
            .unwrap(),
        (Queued::Held, Vec::new())
    );
    assert_eq!(
        conversation
            .send(message("m-2", "steer"), MessageDelivery::Steer)
            .unwrap(),
        (Queued::Held, Vec::new())
    );
    assert_eq!(
        conversation.hear(Heard::SessionReady(Ok("S2".to_string()))),
        (
            vec![ChildObservation::Cleared {
                native_id: Some("S2".to_string())
            }],
            vec![prompt(1, "S2", &["m-2"], "steer")]
        )
    );
    assert_eq!(
        conversation.hear(end_turn(1)),
        (
            vec![answered(&["m-2"], "", "S2")],
            vec![prompt(2, "S2", &["m-1"], "recall")]
        )
    );
}

/// A clear during a turn waits for the turn to end, then makes a new session and sets the model again before reporting cleared.
#[test]
fn a_clear_mid_turn_waits_and_resets_the_model() {
    let (mut conversation, _) = Conversation::new(opening("m/x", None));
    conversation.hear(Heard::Initialized(Ok(())));
    conversation.hear(Heard::SessionReady(Ok("S1".to_string())));
    conversation.hear(Heard::ModelSet(Ok(())));
    conversation
        .send(message("m-1", "work"), MessageDelivery::Wake)
        .unwrap();
    assert_eq!(conversation.clear().unwrap(), (Queued::Held, Vec::new()));
    assert_eq!(
        conversation.hear(end_turn(1)).1,
        vec![Act::NewSession {
            cwd: "/work".to_string()
        }]
    );
    assert_eq!(
        conversation.hear(Heard::SessionReady(Ok("S2".to_string()))),
        (
            Vec::new(),
            vec![Act::SetModel {
                session: "S2".to_string(),
                model: "m/x".to_string()
            }]
        )
    );
    assert_eq!(
        conversation.hear(Heard::ModelSet(Ok(()))).0,
        vec![ChildObservation::Cleared {
            native_id: Some("S2".to_string())
        }]
    );
}

/// A turn that stops on max tokens, max turn requests or a refusal, or errs, fails as an engine error naming why.
#[test]
fn a_turn_that_stops_short_or_errs_fails() {
    let mut conversation = opened();
    conversation
        .send(message("m-1", "a"), MessageDelivery::Wake)
        .unwrap();
    assert_eq!(
        conversation
            .hear(Heard::Answered {
                key: 1,
                stop: Ok(Stop::MaxTokens)
            })
            .0,
        vec![ChildObservation::TurnEnded {
            message_ids: vec!["m-1".to_string()],
            outcome: TurnOutcome::Failed {
                class: FailureClass::EngineError,
                detail: "the turn stopped: max_tokens".to_string(),
                native_id: Some("S1".to_string()),
            },
        }]
    );
    for (key, stop, name) in [
        (2, Stop::MaxTurnRequests, "max_turn_requests"),
        (3, Stop::Refusal, "refusal"),
    ] {
        conversation
            .send(message(&format!("m-{key}"), "b"), MessageDelivery::Wake)
            .unwrap();
        let (seen, _) = conversation.hear(Heard::Answered {
            key,
            stop: Ok(stop),
        });
        assert!(
            matches!(&seen[..], [ChildObservation::TurnEnded {
                outcome: TurnOutcome::Failed { detail, .. }, ..
            }] if detail == &format!("the turn stopped: {name}")),
            "{seen:?}"
        );
    }
    conversation
        .send(message("m-9", "c"), MessageDelivery::Wake)
        .unwrap();
    assert_eq!(
        conversation
            .hear(Heard::Answered {
                key: 4,
                stop: Err("Internal error".to_string())
            })
            .0,
        vec![ChildObservation::TurnEnded {
            message_ids: vec!["m-9".to_string()],
            outcome: TurnOutcome::Failed {
                class: FailureClass::EngineError,
                detail: "Internal error".to_string(),
                native_id: Some("S1".to_string()),
            },
        }]
    );
}

/// An answer when no turn is in flight is ignored, and stray words are not kept for the next turn.
#[test]
fn an_answer_when_idle_is_nothing() {
    let mut conversation = opened();
    assert_eq!(conversation.hear(end_turn(7)), (Vec::new(), Vec::new()));
    // Words with no turn in flight are not kept for the next.
    said(&mut conversation, "msg_x", "stray");
    conversation
        .send(message("m-1", "a"), MessageDelivery::Wake)
        .unwrap();
    assert_eq!(
        conversation.hear(end_turn(1)).0,
        vec![answered(&["m-1"], "", "S1")]
    );
}

/// Ending cancels the running turn, closes the input and names the messages that were still held; afterwards every feed call is refused as closed.
#[test]
fn an_end_cancels_the_turn_closes_the_input_and_names_what_was_held() {
    let mut conversation = opened();
    conversation
        .send(message("m-1", "work"), MessageDelivery::Wake)
        .unwrap();
    conversation
        .send(message("m-2", "later"), MessageDelivery::Wake)
        .unwrap();
    conversation.clear().unwrap();
    assert_eq!(
        conversation.end().unwrap(),
        (
            vec!["m-2".to_string()],
            vec![
                Act::Cancel {
                    session: "S1".to_string()
                },
                Act::CloseInput
            ]
        )
    );
    // The cancelled turn still ends; nothing held follows it.
    assert_eq!(
        conversation.hear(Heard::Answered {
            key: 1,
            stop: Ok(Stop::Cancelled)
        }),
        (
            vec![
                ChildObservation::InterruptAnswered { accepted: true },
                cancelled(&["m-1"], "S1")
            ],
            Vec::new()
        )
    );
    assert_eq!(conversation.end(), Err(FeedError::Closed));
    assert_eq!(conversation.interrupt(), Err(FeedError::Closed));
    assert_eq!(conversation.clear(), Err(FeedError::Closed));
    assert!(conversation.release().is_empty());
}

/// Ending an idle conversation just closes the input.
#[test]
fn an_idle_end_only_closes_the_input() {
    let mut conversation = opened();
    assert_eq!(
        conversation.end().unwrap(),
        (Vec::new(), vec![Act::CloseInput])
    );
}

/// Releasing closes the input exactly once and refuses later messages.
#[test]
fn a_release_closes_the_input_once() {
    let mut conversation = opened();
    assert_eq!(conversation.release(), vec![Act::CloseInput]);
    assert!(conversation.release().is_empty());
    assert_eq!(
        conversation.send(message("m-1", "x"), MessageDelivery::Wake),
        Err(FeedError::Closed)
    );
}

/// If the child exits mid-turn, every prompt in flight is reported cut with the stderr text, then the exit, and later messages are refused.
#[test]
fn an_exit_mid_turn_fails_every_prompt_in_flight() {
    let mut conversation = opened();
    conversation
        .send(message("m-1", "a"), MessageDelivery::Wake)
        .unwrap();
    conversation
        .send(message("m-2", "b"), MessageDelivery::Steer)
        .unwrap();
    let exit = Exit {
        code: Some(7),
        signal: None,
    };
    let failed = |id: &str| ChildObservation::TurnEnded {
        message_ids: vec![id.to_string()],
        outcome: TurnOutcome::Cut {
            native_id: Some("S1".to_string()),
            output: "the engine exited mid-turn: fell over".to_string(),
            exited: true,
        },
    };
    assert_eq!(
        conversation.exited(exit, "fell over".to_string()),
        vec![
            failed("m-1"),
            failed("m-2"),
            ChildObservation::Exited {
                exit,
                detail: "fell over".to_string()
            }
        ]
    );
    assert_eq!(
        conversation.send(message("m-3", "c"), MessageDelivery::Wake),
        Err(FeedError::Closed)
    );
}
