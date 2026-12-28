//! The conversation, fed the stream of real `claude -p --input-format
//! stream-json --output-format stream-json --verbose --replay-user-messages`
//! runs (`fixtures/child_*.jsonl`: the 2026-11-10 probe's logs, with the
//! hook notices dropped, the init events trimmed, and the paths, ids and
//! signatures made up).
//! The races are forced by WHERE in the stream a message is sent, never by
//! time.

use agent_feed_port::{ChildMessage, FeedError, MessageDelivery, Queued};
use engine_ports::{ChildObservation, Exit, FailureClass, TurnOutcome};
use surface_ports::Json;

use crate::conversation::Conversation;

const TWO_TURNS: &str = include_str!("fixtures/child_two_turns.jsonl");
const INTERRUPT: &str = include_str!("fixtures/child_interrupt.jsonl");
/// The `result` lines real claude 2.1.330 printed for a steer's interrupt, in
/// a probe: one while the model streamed, one while a Bash tool ran.
const INTERRUPT_WHILE_STREAMING: &str =
    include_str!("fixtures/interrupt_while_streaming.result.json");
const INTERRUPT_DURING_TOOL: &str = include_str!("fixtures/interrupt_during_tool.result.json");
const CLEAR: &str = include_str!("fixtures/child_clear.jsonl");

fn message(id: &str, text: &str) -> ChildMessage {
    ChildMessage::new(id, text)
}

/// The lines of `stream` up to (not including) the first that holds `marker`,
/// and the rest.
fn split<'a>(stream: &'a str, marker: &str) -> (Vec<&'a str>, Vec<&'a str>) {
    let lines: Vec<&str> = stream.lines().collect();
    let at = lines
        .iter()
        .position(|line| line.contains(marker))
        .unwrap_or_else(|| panic!("{marker} is in the stream"));
    (lines[..at].to_vec(), lines[at..].to_vec())
}

/// `lines` around the first that holds `marker`: before it, it, after it.
fn around<'a>(lines: &[&'a str], marker: &str) -> (Vec<&'a str>, &'a str, Vec<&'a str>) {
    let at = lines
        .iter()
        .position(|line| line.contains(marker))
        .unwrap_or_else(|| panic!("{marker} is in the stream"));
    (lines[..at].to_vec(), lines[at], lines[at + 1..].to_vec())
}

/// What reading `lines` said, but for the pieces of text (`Said`), which one test holds apart, and what it wrote.
fn feed(conversation: &mut Conversation, lines: &[&str]) -> (Vec<ChildObservation>, Vec<String>) {
    let (mut observations, writes) = feed_all(conversation, lines);
    observations.retain(|o| !matches!(o, ChildObservation::Said { .. }));
    (observations, writes)
}

/// What reading `lines` said, whole, and what it wrote.
fn feed_all(
    conversation: &mut Conversation,
    lines: &[&str],
) -> (Vec<ChildObservation>, Vec<String>) {
    let mut observations = Vec::new();
    let mut writes = Vec::new();
    for line in lines {
        let step = conversation.read(line);
        observations.extend(step.observations);
        writes.extend(step.writes);
    }
    (observations, writes)
}

/// The user message line claude is given for message `id`'s `text`: the id is
/// the `uuid` a turn's result names it by.
fn user_line(id: &str, text: &str) -> String {
    Json::object([
        ("type", Json::text("user")),
        ("uuid", Json::text(id)),
        (
            "message",
            Json::object([("role", Json::text("user")), ("content", Json::text(text))]),
        ),
    ])
    .compact()
}

/// The same with a `priority`, as a message written into a turn in flight.
fn priority_line(id: &str, priority: &str, text: &str) -> String {
    Json::object([
        ("type", Json::text("user")),
        ("uuid", Json::text(id)),
        ("priority", Json::text(priority)),
        (
            "message",
            Json::object([("role", Json::text("user")), ("content", Json::text(text))]),
        ),
    ])
    .compact()
}

/// The `/clear` line: a user message with no id.
fn clear_line() -> String {
    Json::object([
        ("type", Json::text("user")),
        (
            "message",
            Json::object([
                ("role", Json::text("user")),
                ("content", Json::text("/clear")),
            ]),
        ),
    ])
    .compact()
}

fn answered(answer: &str, native: &str) -> TurnOutcome {
    TurnOutcome::Answered {
        answer: answer.to_string(),
        native_id: Some(native.to_string()),
    }
}

/// The echo claude prints once it has SUBMITTED a user message
/// (`--replay-user-messages`): the turn it starts.
const ECHO: &str =
    r#"{"type":"user","isReplay":true,"message":{"role":"user","content":"x"},"session_id":"n"}"#;

/// The `result` of a turn that answered `hi`.
const RESULT: &str =
    r#"{"type":"result","subtype":"success","is_error":false,"result":"hi","session_id":"n"}"#;

fn session_of(stream: &str) -> String {
    let first = Json::parse(stream.lines().next().unwrap()).unwrap();
    first
        .get("session_id")
        .and_then(Json::as_str)
        .unwrap()
        .to_string()
}

/// A wake to an idle child is written at once as a single user message line carrying the message id.
#[test]
fn a_wake_to_an_idle_child_is_written_as_one_user_message_line() {
    let mut conversation = Conversation::default();
    let (queued, writes) = conversation
        .send(
            message("m-1", "Reply only with the word ONE."),
            MessageDelivery::Wake,
        )
        .unwrap();
    assert_eq!(queued, Queued::Written);
    assert_eq!(
        writes,
        vec![user_line("m-1", "Reply only with the word ONE.")]
    );
    assert_eq!(
        writes[0],
        r#"{"type":"user","uuid":"m-1","message":{"role":"user","content":"Reply only with the word ONE."}}"#
    );
}

/// A resent message id is dropped whatever its delivery, so the agent's LLM is never fed the same message twice, while a new id is still taken.
#[test]
fn a_message_id_the_conversation_already_took_is_dropped() {
    let mut conversation = Conversation::default();
    let (queued, writes) = conversation
        .send(message("m-1", "ONE."), MessageDelivery::Wake)
        .unwrap();
    assert_eq!((queued, writes.len()), (Queued::Written, 1));
    for delivery in [
        MessageDelivery::Wake,
        MessageDelivery::Steer,
        MessageDelivery::Urgent,
        MessageDelivery::Interrupt,
    ] {
        let (queued, writes) = conversation.send(message("m-1", "ONE."), delivery).unwrap();
        assert_eq!(
            (queued, writes),
            (Queued::Already, Vec::new()),
            "{delivery:?}"
        );
    }
    let (queued, _) = conversation
        .send(message("m-2", "TWO."), MessageDelivery::Wake)
        .unwrap();
    assert_eq!(queued, Queued::Held, "a new id is still taken");
}

/// The first init event names the child's native session, and the echo of the user message is what starts the turn, which the result then ends with its answer.
#[test]
fn the_first_init_names_the_child_and_the_echo_starts_the_turn() {
    let session = session_of(TWO_TURNS);
    assert_eq!(session.len(), 36);
    let mut conversation = Conversation::default();
    conversation
        .send(
            message("m-1", "Reply only with the word ONE."),
            MessageDelivery::Wake,
        )
        .unwrap();
    let (before, rest) = split(TWO_TURNS, r#""type":"result""#);
    let (observations, writes) = feed(&mut conversation, &before);
    assert!(writes.is_empty(), "{writes:?}");
    assert_eq!(
        observations,
        vec![
            ChildObservation::Started {
                native_id: session.clone()
            },
            ChildObservation::TurnStarted {
                message_ids: vec!["m-1".to_string()]
            },
        ]
    );
    let (observations, _) = feed(&mut conversation, &rest[..1]);
    assert_eq!(
        observations,
        vec![ChildObservation::TurnEnded {
            message_ids: vec!["m-1".to_string()],
            outcome: answered("ONE", &session),
        }]
    );
}

/// A wake sent while a turn runs is held, writes nothing, and is written only when the running turn's result arrives.
#[test]
fn a_wake_sent_mid_turn_is_held_and_written_when_the_turn_ends() {
    let session = session_of(TWO_TURNS);
    let mut conversation = Conversation::default();
    conversation
        .send(
            message("m-1", "Reply only with the word ONE."),
            MessageDelivery::Wake,
        )
        .unwrap();
    let (before, rest) = split(TWO_TURNS, r#""type":"result""#);
    feed(&mut conversation, &before);
    // Mid-turn: the turn's echo is read, its result is not.
    let second = "What word did you reply with last time? Reply with it and the word TWO.";
    let (queued, writes) = conversation
        .send(message("m-2", second), MessageDelivery::Wake)
        .unwrap();
    assert_eq!(queued, Queued::Held);
    assert!(writes.is_empty(), "nothing is written mid-turn: {writes:?}");
    let (observations, writes) = feed(&mut conversation, &rest);
    assert_eq!(writes, vec![user_line("m-2", second)]);
    assert_eq!(
        observations,
        vec![
            ChildObservation::TurnEnded {
                message_ids: vec!["m-1".to_string()],
                outcome: answered("ONE", &session),
            },
            ChildObservation::TurnStarted {
                message_ids: vec!["m-2".to_string()]
            },
            ChildObservation::TurnEnded {
                message_ids: vec!["m-2".to_string()],
                outcome: answered("ONE TWO", &session),
            },
        ]
    );
}

/// An interrupt mid-turn asks claude to interrupt once, the cut turn ends cut, the interrupting message is written ahead of the held wake, and the held wake follows that turn.
#[test]
fn an_interrupt_mid_turn_cuts_it_and_is_the_next_turn_before_a_held_wake() {
    let session = session_of(INTERRUPT);
    let mut conversation = Conversation::default();
    conversation
        .send(
            message("m-1", "Write the numbers..."),
            MessageDelivery::Wake,
        )
        .unwrap();
    // Mid-delta: the text block has started streaming, nothing has answered.
    let (before, rest) = split(INTERRUPT, r#""type":"control_response""#);
    let (observations, _) = feed(&mut conversation, &before);
    assert!(observations.contains(&ChildObservation::TurnStarted {
        message_ids: vec!["m-1".to_string()]
    }));
    let (queued, writes) = conversation
        .send(message("m-2", "a held wake"), MessageDelivery::Wake)
        .unwrap();
    assert_eq!((queued, writes.len()), (Queued::Held, 0));
    let (queued, writes) = conversation
        .send(
            message("m-3", "Reply only with the word BANANA."),
            MessageDelivery::Interrupt,
        )
        .unwrap();
    assert_eq!(queued, Queued::Interrupting);
    assert_eq!(
        writes,
        vec![
            r#"{"type":"control_request","request_id":"ctxloom-interrupt-1","request":{"subtype":"interrupt"}}"#
        ]
    );
    // The cut turn's result writes the interrupt's message, never the held wake.
    let (head, result, after) = around(&rest, r#""subtype":"error_during_execution""#);
    let (observations, writes) = feed(&mut conversation, &head);
    assert_eq!(
        observations,
        vec![ChildObservation::InterruptAnswered { accepted: true }]
    );
    assert!(writes.is_empty(), "{writes:?}");
    let (observations, writes) = feed(&mut conversation, &[result]);
    assert_eq!(
        writes,
        vec![user_line("m-3", "Reply only with the word BANANA.")]
    );
    assert_eq!(
        observations,
        vec![ChildObservation::TurnEnded {
            message_ids: vec!["m-1".to_string()],
            outcome: TurnOutcome::Cut {
                native_id: Some(session.clone()),
                output: String::new(),
                exited: false,
            },
        }]
    );
    // The probe's queued BANANA turn is the steer's: echo, then its answer;
    // and its end writes the held wake.
    let (observations, writes) = feed(&mut conversation, &after);
    assert_eq!(writes, vec![user_line("m-2", "a held wake")]);
    assert_eq!(
        observations,
        vec![
            ChildObservation::TurnStarted {
                message_ids: vec!["m-3".to_string()]
            },
            ChildObservation::TurnEnded {
                message_ids: vec!["m-3".to_string()],
                outcome: answered("BANANA", &session),
            },
        ]
    );
}

/// A second interrupt message queues behind the first and asks no second interrupt, and held messages then follow in order.
#[test]
fn a_second_interrupt_goes_after_the_first_and_asks_no_second_interrupt() {
    let mut conversation = Conversation::default();
    conversation
        .send(message("m-1", "long"), MessageDelivery::Wake)
        .unwrap();
    conversation
        .send(message("w", "wake"), MessageDelivery::Wake)
        .unwrap();
    let (_, first) = conversation
        .send(message("s-1", "first"), MessageDelivery::Interrupt)
        .unwrap();
    let (queued, second) = conversation
        .send(message("s-2", "second"), MessageDelivery::Interrupt)
        .unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(queued, Queued::Interrupting);
    assert!(second.is_empty(), "{second:?}");
    assert_eq!(conversation.interrupt().unwrap(), (false, Vec::new()));
    let ends = |c: &mut Conversation| {
        c.read(ECHO);
        c.read(r#"{"type":"result","subtype":"success","is_error":false,"result":"x","session_id":"n"}"#)
            .writes
    };
    assert_eq!(ends(&mut conversation), vec![user_line("s-1", "first")]);
    assert_eq!(ends(&mut conversation), vec![user_line("s-2", "second")]);
    assert_eq!(ends(&mut conversation), vec![user_line("w", "wake")]);
    assert_eq!(ends(&mut conversation), Vec::<String>::new());
}

/// Steer, urgent and interrupt deliveries to an idle child are plain wakes, written at once.
#[test]
fn a_steer_an_urgent_or_an_interrupt_to_an_idle_child_is_a_wake() {
    for delivery in [
        MessageDelivery::Steer,
        MessageDelivery::Urgent,
        MessageDelivery::Interrupt,
    ] {
        let mut conversation = Conversation::default();
        let (queued, writes) = conversation.send(message("m-1", "go"), delivery).unwrap();
        assert_eq!(queued, Queued::Written, "{delivery:?}");
        assert_eq!(writes, vec![user_line("m-1", "go")], "{delivery:?}");
    }
}

/// What the adapter declares is what its conversation takes with a turn in flight, and the other way
/// round: a declared delivery is never refused, and an undeclared one is (the send lowers it first, so the adapter never guesses a kind).
#[test]
fn every_delivery_is_declared_exactly_when_the_conversation_takes_it() {
    use engine_ports::ChildEngine;
    let declared = crate::Claude::default().deliveries();
    for delivery in [
        MessageDelivery::Wake,
        MessageDelivery::Steer,
        MessageDelivery::Urgent,
        MessageDelivery::Interrupt,
    ] {
        let sent = in_flight(false).send(message("m-x", "go"), delivery);
        assert_eq!(
            declared.contains(&delivery),
            !matches!(sent, Err(FeedError::DeliveryUnsupported { .. })),
            "{delivery:?}: {sent:?}"
        );
    }
}

/// An interrupt is requested only when a turn is in flight, and each request gets its own request id.
#[test]
fn an_interrupt_asks_only_a_turn_in_flight() {
    let mut conversation = Conversation::default();
    assert_eq!(conversation.interrupt().unwrap(), (false, Vec::new()));
    conversation
        .send(message("m-1", "go"), MessageDelivery::Wake)
        .unwrap();
    let (asked, writes) = conversation.interrupt().unwrap();
    assert!(asked);
    assert_eq!(writes.len(), 1);
    assert!(writes[0].contains(r#""subtype":"interrupt""#), "{writes:?}");
    // The next one has a request id of its own.
    conversation.read(ECHO);
    conversation.read(r#"{"type":"result","subtype":"success","result":"","session_id":"n"}"#);
    conversation
        .send(message("m-2", "go"), MessageDelivery::Wake)
        .unwrap();
    let (_, writes) = conversation.interrupt().unwrap();
    assert!(writes[0].contains("ctxloom-interrupt-2"), "{writes:?}");
}

/// A clear writes `/clear`, reports cleared with the new native session id when the reset result arrives, and the next turn runs under the new id.
#[test]
fn a_clear_rotates_the_native_id_and_the_next_turn_runs_under_it() {
    let first = session_of(CLEAR);
    let mut conversation = Conversation::default();
    conversation
        .send(
            message("m-1", "Remember the word PELICAN. Reply only OK."),
            MessageDelivery::Wake,
        )
        .unwrap();
    let (turn, rest) = split(CLEAR, r#""type":"conversation_reset""#);
    let (observations, _) = feed(&mut conversation, &turn);
    assert_eq!(
        observations.last(),
        Some(&ChildObservation::TurnEnded {
            message_ids: vec!["m-1".to_string()],
            outcome: answered("OK", &first),
        })
    );
    let (queued, writes) = conversation.clear().unwrap();
    assert_eq!(queued, Queued::Written);
    assert_eq!(writes, vec![clear_line()]);
    let (head, cleared, after) = around(&rest, r#""num_turns":0"#);
    let (observations, _) = feed(&mut conversation, &head);
    assert!(observations.is_empty(), "{observations:?}");
    let (observations, _) = feed(&mut conversation, &[cleared]);
    let second = "00000000-0000-4000-8000-000000000002".to_string();
    assert_ne!(first, second);
    assert_eq!(
        observations,
        vec![ChildObservation::Cleared {
            native_id: Some(second.clone())
        }]
    );
    conversation
        .send(message("m-2", "what word?"), MessageDelivery::Wake)
        .unwrap();
    let (observations, _) = feed(&mut conversation, &after);
    assert_eq!(
        observations,
        vec![
            ChildObservation::TurnStarted {
                message_ids: vec!["m-2".to_string()]
            },
            ChildObservation::TurnEnded {
                message_ids: vec!["m-2".to_string()],
                outcome: answered("NONE", &second),
            },
        ]
    );
}

/// A clear during a turn waits for it and goes ahead of a later wake, and a steer sent during the clear waits for the clear to finish.
#[test]
fn a_clear_mid_turn_waits_for_the_turn_and_goes_before_a_later_wake() {
    let mut conversation = Conversation::default();
    conversation
        .send(message("m-1", "one"), MessageDelivery::Wake)
        .unwrap();
    assert_eq!(conversation.clear().unwrap(), (Queued::Held, Vec::new()));
    conversation
        .send(message("m-2", "two"), MessageDelivery::Wake)
        .unwrap();
    let end = r#"{"type":"result","subtype":"success","result":"","session_id":"n"}"#;
    conversation.read(ECHO);
    assert_eq!(conversation.read(end).writes, vec![clear_line()]);
    // A steer during a clear waits for it: a clear is not interrupted.
    let (queued, writes) = conversation
        .send(message("s-1", "steer"), MessageDelivery::Steer)
        .unwrap();
    assert_eq!((queued, writes.len()), (Queued::Held, 0));
    let step = conversation.read(end);
    assert_eq!(
        step.observations,
        vec![ChildObservation::Cleared { native_id: None }]
    );
    assert_eq!(step.writes, vec![user_line("s-1", "steer")]);
    conversation.read(ECHO);
    assert_eq!(conversation.read(end).writes, vec![user_line("m-2", "two")]);
}

/// A result when no turn of ours was submitted ends nothing and writes nothing.
#[test]
fn a_result_with_no_turn_submitted_ends_no_turn() {
    let mut conversation = Conversation::default();
    let step = conversation.read(RESULT);
    assert_eq!(step.observations, Vec::new());
    assert!(step.writes.is_empty());
}

/// The result of a prompt blocked by a hook (no model turn) ends no turn, and the real prompt's own start and result do, writing the next held message.
#[test]
fn a_result_for_a_blocked_prompt_ends_no_turn_and_the_real_turns_own_result_does() {
    let mut conversation = Conversation::default();
    conversation
        .send(message("m-1", "real"), MessageDelivery::Wake)
        .unwrap();
    conversation
        .send(message("m-2", "next"), MessageDelivery::Wake)
        .unwrap();
    // The blocked wake line's result: no turn of ours was submitted.
    let blocked = conversation.read(RESULT);
    assert_eq!(blocked.observations, Vec::new());
    assert!(
        blocked.writes.is_empty(),
        "the turn in flight is still in flight: {:?}",
        blocked.writes
    );
    // The real prompt is submitted, then its own result ends it.
    let started = conversation.read(ECHO);
    assert_eq!(
        started.observations,
        vec![ChildObservation::TurnStarted {
            message_ids: vec!["m-1".to_string()]
        }]
    );
    let ended = conversation.read(RESULT);
    assert_eq!(
        ended.observations,
        vec![ChildObservation::TurnEnded {
            message_ids: vec!["m-1".to_string()],
            outcome: answered("hi", "n"),
        }]
    );
    assert_eq!(ended.writes, vec![user_line("m-2", "next")]);
}

/// An error result is a failed turn classed by its API status, so a 429 is rate limited, keeping the session id.
#[test]
fn an_error_result_is_classed_by_its_status() {
    let mut conversation = Conversation::default();
    conversation
        .send(message("m-1", "go"), MessageDelivery::Wake)
        .unwrap();
    let step = conversation.read(
        r#"{"type":"result","subtype":"success","is_error":true,"api_error_status":429,"result":"API Error: 429","session_id":"n"}"#,
    );
    assert_eq!(
        step.observations,
        vec![ChildObservation::TurnEnded {
            message_ids: vec!["m-1".to_string()],
            outcome: TurnOutcome::Failed {
                class: FailureClass::RateLimited,
                detail: "API Error: 429".to_string(),
                native_id: Some("n".to_string()),
            },
        }]
    );
}

/// A conversation with a turn in flight, optionally already interrupted.
fn in_flight(interrupted: bool) -> Conversation {
    let mut conversation = Conversation::default();
    conversation
        .send(message("m-1", "go"), MessageDelivery::Wake)
        .unwrap();
    if interrupted {
        conversation
            .send(message("m-2", "stop"), MessageDelivery::Interrupt)
            .unwrap();
    }
    conversation
}

fn failure_class(conversation: &mut Conversation, result: &str) -> FailureClass {
    let step = conversation.read(result.trim());
    let [ChildObservation::TurnEnded {
        outcome: TurnOutcome::Failed { class, .. },
        ..
    }] = step.observations.as_slice()
    else {
        panic!("{:?}", step.observations)
    };
    *class
}

fn is_cut(conversation: &mut Conversation, result: &str) -> bool {
    let step = conversation.read(result.trim());
    matches!(
        step.observations.as_slice(),
        [ChildObservation::TurnEnded {
            outcome: TurnOutcome::Cut { .. },
            ..
        }]
    )
}

/// A turn we interrupted is cut whether claude was streaming or running a tool when it stopped.
#[test]
fn an_aborted_turn_is_cut_whatever_it_was_doing_when_claude_stopped_it() {
    for result in [INTERRUPT_WHILE_STREAMING, INTERRUPT_DURING_TOOL] {
        assert!(is_cut(&mut in_flight(true), result), "{result}");
    }
}

/// After our interrupt an error result is a cut even for a reason we do not know, while the same line with no interrupt is an engine error.
#[test]
fn an_error_result_after_our_interrupt_is_cut_even_for_an_unknown_reason() {
    let result = r#"{"type":"result","subtype":"error_during_execution","is_error":true,"api_error_status":null,"terminal_reason":"some_future_reason","session_id":"n"}"#;
    assert!(is_cut(&mut in_flight(true), result));
    // Not asked to stop: the same line is an engine error.
    assert_eq!(
        failure_class(&mut in_flight(false), result),
        FailureClass::EngineError
    );
}

/// A real API failure that lands during an interrupt keeps its own failure class instead of being read as a cut.
#[test]
fn an_api_failure_during_an_interrupt_keeps_its_own_class() {
    let result = r#"{"type":"result","subtype":"success","is_error":true,"api_error_status":429,"terminal_reason":"api_error","result":"API Error: 429","session_id":"n"}"#;
    assert_eq!(
        failure_class(&mut in_flight(true), result),
        FailureClass::RateLimited
    );
}

/// Lines that are not JSON, empty, not objects, or of an unknown event type produce no observation and no write.
#[test]
fn an_unparsable_line_and_an_unknown_event_say_nothing() {
    let mut conversation = Conversation::default();
    for line in ["not json", "", r#"{"type":"rate_limit_event"}"#, "[1,2]"] {
        let step = conversation.read(line);
        assert!(step.observations.is_empty(), "{line}");
        assert!(step.writes.is_empty(), "{line}");
    }
}

/// A control response that errors is reported as an interrupt not accepted.
#[test]
fn a_refused_interrupt_is_heard_as_refused() {
    let mut conversation = Conversation::default();
    let step = conversation.read(
        r#"{"type":"control_response","response":{"subtype":"error","request_id":"ctxloom-interrupt-1","error":"no turn"}}"#,
    );
    assert_eq!(
        step.observations,
        vec![ChildObservation::InterruptAnswered { accepted: false }]
    );
}

/// Ending interrupts the turn in flight, names the messages that were never written, refuses every later call as closed, and writes nothing more.
#[test]
fn ending_interrupts_the_turn_in_flight_and_answers_what_was_never_written() {
    let mut conversation = Conversation::default();
    conversation
        .send(message("m-1", "one"), MessageDelivery::Wake)
        .unwrap();
    conversation
        .send(message("m-2", "two"), MessageDelivery::Wake)
        .unwrap();
    let (undelivered, writes) = conversation.end().unwrap();
    assert_eq!(undelivered, vec!["m-2".to_string()]);
    assert_eq!(writes.len(), 1);
    assert!(writes[0].contains("interrupt"), "{writes:?}");
    conversation.read(ECHO);
    // Ended: nothing more is taken, and the end writes nothing more.
    assert_eq!(
        conversation.send(message("m-3", "three"), MessageDelivery::Wake),
        Err(FeedError::Closed)
    );
    assert_eq!(conversation.clear(), Err(FeedError::Closed));
    assert_eq!(conversation.interrupt(), Err(FeedError::Closed));
    assert_eq!(conversation.end(), Err(FeedError::Closed));
    let step =
        conversation.read(r#"{"type":"result","subtype":"success","result":"","session_id":"n"}"#);
    assert!(step.writes.is_empty(), "{:?}", step.writes);
    assert_eq!(step.observations.len(), 1);
}

/// Ending an idle conversation asks for no interrupt and names nothing undelivered.
#[test]
fn an_idle_end_asks_no_interrupt() {
    let mut conversation = Conversation::default();
    assert_eq!(conversation.end().unwrap(), (Vec::new(), Vec::new()));
}

/// If the child exits mid-turn the turn is reported cut with the stderr text, then the exit, and later messages are refused.
#[test]
fn an_exit_mid_turn_ends_the_turn_failed_then_the_child() {
    let mut conversation = Conversation::default();
    conversation
        .send(message("m-1", "one"), MessageDelivery::Wake)
        .unwrap();
    let exit = Exit {
        code: Some(3),
        signal: None,
    };
    let observations = conversation.exited(exit, "boom".to_string());
    assert_eq!(
        observations,
        vec![
            ChildObservation::TurnEnded {
                message_ids: vec!["m-1".to_string()],
                outcome: TurnOutcome::Cut {
                    native_id: None,
                    output: "the engine exited mid-turn: boom".to_string(),
                    exited: true
                },
            },
            ChildObservation::Exited {
                exit,
                detail: "boom".to_string()
            },
        ]
    );
    assert_eq!(
        conversation.send(message("m-2", "two"), MessageDelivery::Wake),
        Err(FeedError::Closed)
    );
}

/// An idle child's exit is reported alone, with no turn ended.
#[test]
fn an_idle_exit_is_the_exit_alone() {
    let mut conversation = Conversation::default();
    let exit = Exit {
        code: Some(0),
        signal: None,
    };
    assert_eq!(
        conversation.exited(exit, String::new()),
        vec![ChildObservation::Exited {
            exit,
            detail: String::new()
        }]
    );
}

/// A steer to a turn in flight is written at once with priority `next` and its own id, holding nothing and asking no interrupt.
#[test]
fn a_steer_to_a_busy_turn_is_written_at_once_with_priority_next() {
    let mut conversation = Conversation::default();
    conversation
        .send(message("m-1", "long"), MessageDelivery::Wake)
        .unwrap();
    conversation.read(ECHO);
    let (queued, writes) = conversation
        .send(message("s-1", "look at B"), MessageDelivery::Steer)
        .unwrap();
    assert_eq!(queued, Queued::Written);
    assert_eq!(writes, vec![priority_line("s-1", "next", "look at B")]);
    // No interrupt was asked.
    assert!(conversation.interrupt().unwrap().0);
}

/// The echo of a steer that joined a turn starts no new turn, and the turn's result naming both messages ends it with both.
#[test]
fn a_joined_messages_echo_starts_nothing_and_the_result_ends_the_turn_with_both() {
    let mut conversation = Conversation::default();
    conversation
        .send(message("m-1", "long"), MessageDelivery::Wake)
        .unwrap();
    let started = conversation.read(ECHO);
    assert_eq!(started.observations.len(), 1);
    conversation
        .send(message("s-1", "look at B"), MessageDelivery::Steer)
        .unwrap();
    assert_eq!(conversation.read(ECHO).observations, Vec::new());
    let step = conversation.read(
        r#"{"type":"result","subtype":"success","is_error":false,"result":"done","user_message_uuids":["m-1","s-1"],"session_id":"n"}"#,
    );
    assert_eq!(
        step.observations,
        vec![ChildObservation::TurnEnded {
            message_ids: vec!["m-1".to_string(), "s-1".to_string()],
            outcome: answered("done", "n"),
        }]
    );
}

/// A steer the finishing turn did not read starts the next turn on its own, with a wake held behind it written only after that turn.
#[test]
fn a_steer_the_turn_ended_before_reading_starts_the_next_turn() {
    let mut conversation = Conversation::default();
    conversation
        .send(message("m-1", "write"), MessageDelivery::Wake)
        .unwrap();
    conversation.read(ECHO);
    conversation
        .send(message("s-1", "look at B"), MessageDelivery::Steer)
        .unwrap();
    // A wake held behind them is not written while claude carries the steer.
    conversation
        .send(message("w-1", "later"), MessageDelivery::Wake)
        .unwrap();
    let ended = conversation.read(
        r#"{"type":"result","subtype":"success","is_error":false,"result":"text","user_message_uuids":["m-1"],"session_id":"n"}"#,
    );
    assert_eq!(
        ended.observations,
        vec![ChildObservation::TurnEnded {
            message_ids: vec!["m-1".to_string()],
            outcome: answered("text", "n"),
        }]
    );
    assert!(ended.writes.is_empty(), "{:?}", ended.writes);
    let started = conversation.read(ECHO);
    assert_eq!(
        started.observations,
        vec![ChildObservation::TurnStarted {
            message_ids: vec!["s-1".to_string()]
        }]
    );
    let second = conversation.read(RESULT);
    assert_eq!(
        second.observations,
        vec![ChildObservation::TurnEnded {
            message_ids: vec!["s-1".to_string()],
            outcome: answered("hi", "n"),
        }]
    );
    assert_eq!(second.writes, vec![user_line("w-1", "later")]);
}

/// An urgent to a busy turn is written at once with priority `now`; claude ends the turn without an error, which is a cut, and starts the next turn on the urgent message.
#[test]
fn an_urgent_to_a_busy_turn_is_written_at_once_with_priority_now_and_cuts_the_turn() {
    let mut conversation = Conversation::default();
    conversation
        .send(message("m-1", "long"), MessageDelivery::Wake)
        .unwrap();
    conversation.read(ECHO);
    let (queued, writes) = conversation
        .send(message("u-1", "stop writing"), MessageDelivery::Urgent)
        .unwrap();
    assert_eq!(queued, Queued::Written);
    assert_eq!(writes, vec![priority_line("u-1", "now", "stop writing")]);
    let ended = conversation.read(
        r#"{"type":"result","subtype":"success","is_error":false,"terminal_reason":"aborted_tools","user_message_uuids":["m-1"],"session_id":"n"}"#,
    );
    assert_eq!(
        ended.observations,
        vec![ChildObservation::TurnEnded {
            message_ids: vec!["m-1".to_string()],
            outcome: TurnOutcome::Cut {
                native_id: Some("n".to_string()),
                output: String::new(),
                exited: false,
            },
        }]
    );
    assert_eq!(
        conversation.read(ECHO).observations,
        vec![ChildObservation::TurnStarted {
            message_ids: vec!["u-1".to_string()]
        }]
    );
}

/// A child resumed to go on with the turn that was cut: claude takes that turn up without an echo and answers it with a `result`
/// that names none of ours, so the turn it ends names no message.
#[test]
fn a_child_that_goes_on_with_a_cut_turn_ends_it_with_a_result_and_names_no_message() {
    let mut conversation = Conversation::continuing();
    // A message that comes while the cut turn is gone on with waits for its end, as it waits for any turn.
    let (queued, writes) = conversation
        .send(message("m-1", "next"), MessageDelivery::Wake)
        .unwrap();
    assert_eq!((queued, writes), (Queued::Held, Vec::new()));
    let step = conversation.read(RESULT);
    assert_eq!(
        step.observations,
        vec![ChildObservation::TurnEnded {
            message_ids: Vec::new(),
            outcome: answered("hi", "n"),
        }]
    );
    assert_eq!(step.writes, vec![user_line("m-1", "next")]);
    // The turn that follows is an ordinary one.
    assert_eq!(
        conversation.read(ECHO).observations,
        vec![ChildObservation::TurnStarted {
            message_ids: vec!["m-1".to_string()]
        }]
    );
}

/// The gone-on turn is only the first: a conversation that is not told to continue ends no turn that it did not write.
#[test]
fn a_conversation_that_is_not_continuing_ignores_a_result_it_did_not_ask_for() {
    let mut conversation = Conversation::default();
    assert_eq!(conversation.read(RESULT).observations, Vec::new());
}

/// A child that exits in the turn it went on with ends it, then exits.
#[test]
fn a_continued_turn_that_the_engine_exits_in_ends_cut_and_names_no_message() {
    let mut conversation = Conversation::continuing();
    let observed = conversation.exited(
        Exit {
            code: Some(1),
            signal: None,
        },
        "gone".to_string(),
    );
    assert!(matches!(
        observed.as_slice(),
        [
            ChildObservation::TurnEnded { message_ids, outcome: TurnOutcome::Cut { exited: true, .. } },
            ChildObservation::Exited { .. }
        ] if message_ids.is_empty()
    ));
}

/// The result of a turn that claude took up by itself names the messages that were cut with it: they are what the turn answered.
#[test]
fn a_continued_turn_is_answered_with_the_messages_its_result_names() {
    let mut conversation = Conversation::continuing();
    let step = conversation.read(
        r#"{"type":"result","subtype":"success","is_error":false,"result":"hi","user_message_uuids":["m-1","m-2"],"session_id":"n"}"#,
    );
    assert_eq!(
        step.observations,
        vec![ChildObservation::TurnEnded {
            message_ids: vec!["m-1".to_string(), "m-2".to_string()],
            outcome: answered("hi", "n"),
        }]
    );
}

/// A `rate_limit_event` whose status is `allowed` (the form that real claude printed in the fixtures, with the time at which the
/// window resets) says nothing of a limit; one whose status is `rejected` (the form that claude's documentation gives for a refusal,
/// not seen here) says that the usage limit is reached, and when it lifts where it names the time.
#[test]
fn only_a_rejected_rate_limit_event_is_a_limit_and_names_when_it_lifts() {
    let mut conversation = Conversation::default();
    let allowed = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","resetsAt":1794783600,"rateLimitType":"seven_day"},"session_id":"n"}"#;
    assert!(conversation.read(allowed).observations.is_empty());
    let rejected = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":1794783600,"rateLimitType":"seven_day"},"session_id":"n"}"#;
    assert_eq!(
        conversation.read(rejected).observations,
        vec![ChildObservation::LimitReached {
            resets_at: Some(1_794_783_600)
        }]
    );
    let no_time =
        r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected"},"session_id":"n"}"#;
    assert_eq!(
        conversation.read(no_time).observations,
        vec![ChildObservation::LimitReached { resets_at: None }]
    );
    let odd_time = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":"soon"},"session_id":"n"}"#;
    assert_eq!(
        conversation.read(odd_time).observations,
        vec![ChildObservation::LimitReached { resets_at: None }],
        "a time that is not a number is no time"
    );
}

/// What claude writes while a turn runs is shown as it comes, piece by piece, in the order of the stream and before the turn's end;
/// a piece of a subagent (a `parent_tool_use_id`) is not the turn's own text, and a thought is no text.
#[test]
fn the_text_a_turn_writes_is_observed_piece_by_piece_before_its_end() {
    let mut conversation = Conversation::default();
    conversation
        .send(
            message("m-1", "Reply only with the word ONE."),
            MessageDelivery::Wake,
        )
        .unwrap();
    let lines: Vec<&str> = TWO_TURNS.lines().collect();
    let first_result = lines
        .iter()
        .position(|line| line.contains(r#""type":"result""#))
        .expect("a result");
    let (observations, _) = feed_all(&mut conversation, &lines[..=first_result]);
    let said: Vec<&str> = observations
        .iter()
        .filter_map(|o| match o {
            ChildObservation::Said { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(said, vec!["ONE"]);
    let end = observations
        .iter()
        .position(|o| matches!(o, ChildObservation::TurnEnded { .. }))
        .expect("the first turn ended");
    let piece = observations
        .iter()
        .position(|o| matches!(o, ChildObservation::Said { .. }))
        .expect("a piece");
    assert!(piece < end, "the piece comes before the turn's end");

    let sub = r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"inner"}},"session_id":"s","parent_tool_use_id":"toolu_1"}"#;
    let thought = r#"{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hm"}},"session_id":"s","parent_tool_use_id":null}"#;
    let (observations, _) = feed_all(&mut conversation, &[sub, thought]);
    assert!(observations.is_empty(), "{observations:?}");
}

/// Opt-in (review of 28 December, suspicion 9): a program that refuses a blocked prompt ends that turn, as failed and not taken, with
/// what the hook said, and writes the next held message. Without it (today's program) the result ends nothing: the test above.
#[test]
fn a_result_for_a_blocked_prompt_ends_the_turn_as_refused_when_the_program_refuses_them() {
    let mut conversation = Conversation {
        refuses_blocked: true,
        ..Conversation::default()
    };
    conversation
        .send(message("m-1", "real"), MessageDelivery::Wake)
        .unwrap();
    conversation
        .send(message("m-2", "next"), MessageDelivery::Wake)
        .unwrap();
    let blocked = conversation.read(
        r#"{"type":"result","subtype":"success","is_error":false,"result":"UserPromptSubmit operation blocked by hook: no","session_id":"s"}"#,
    );
    assert_eq!(
        blocked.observations,
        vec![ChildObservation::TurnEnded {
            message_ids: vec!["m-1".to_string()],
            outcome: TurnOutcome::Failed {
                class: FailureClass::EngineError,
                detail: "the message was refused, and not taken: UserPromptSubmit operation blocked by hook: no"
                    .to_string(),
                native_id: Some("s".to_string()),
            },
        }]
    );
    assert_eq!(blocked.writes, vec![user_line("m-2", "next")]);
}

/// Review of 28 December (second round), S1: a `result` that comes before the echo and does not say "operation blocked by hook" is not
/// a blocked prompt's: it is an agent's turn of its own (a background command ended), and ends nothing, as before the opt-in.
#[test]
fn a_result_before_the_echo_that_is_no_block_ends_no_turn_even_when_the_program_refuses_blocked_prompts(
) {
    let mut conversation = Conversation {
        refuses_blocked: true,
        ..Conversation::default()
    };
    conversation
        .send(message("m-1", "real"), MessageDelivery::Wake)
        .unwrap();
    conversation
        .send(message("m-2", "next"), MessageDelivery::Wake)
        .unwrap();
    let own_turn = conversation.read(
        r#"{"type":"result","subtype":"success","is_error":false,"result":"the background command ended","session_id":"s"}"#,
    );
    assert_eq!(own_turn.observations, Vec::new());
    assert!(own_turn.writes.is_empty(), "{:?}", own_turn.writes);
    // The message's own echo and result are still its own.
    let started = conversation.read(ECHO);
    assert_eq!(
        started.observations,
        vec![ChildObservation::TurnStarted {
            message_ids: vec!["m-1".to_string()]
        }]
    );
    let ended = conversation.read(RESULT);
    assert!(
        matches!(
            ended.observations.as_slice(),
            [ChildObservation::TurnEnded {
                outcome: TurnOutcome::Answered { .. },
                ..
            }]
        ),
        "{:?}",
        ended.observations
    );
}

/// Measured on claude 2.1.358: a hook that answers `continue: false` blocks the prompt with other words, and no echo.
#[test]
fn a_result_for_a_prompt_that_a_hook_stopped_with_continue_false_ends_the_turn_as_refused() {
    let mut conversation = Conversation {
        refuses_blocked: true,
        ..Conversation::default()
    };
    conversation
        .send(message("m-1", "real"), MessageDelivery::Wake)
        .unwrap();
    let stopped = conversation.read(
        r#"{"type":"result","subtype":"success","is_error":false,"result":"Operation stopped by hook: no","session_id":"s"}"#,
    );
    assert!(
        matches!(
            stopped.observations.as_slice(),
            [ChildObservation::TurnEnded {
                outcome: TurnOutcome::Failed { .. },
                ..
            }]
        ),
        "{:?}",
        stopped.observations
    );
}
