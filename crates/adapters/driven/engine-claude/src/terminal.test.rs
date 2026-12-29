use engine_ports::{ChildObservation, FailureClass, TurnOutcome};

use super::*;

const SESSION_START: &str = include_str!("fixtures/session_start.json");
const USER_PROMPT_SUBMIT: &str = include_str!("fixtures/user_prompt_submit.json");
const STOP: &str = include_str!("fixtures/stop.json");
const SESSION: &str = "9d764b45-a56a-48d7-ac9d-c2a16c5669f1";

/// A SessionStart hook is the agent up, under the session id its payload names.
#[test]
fn a_session_start_is_the_agent_up_under_its_session() {
    assert_eq!(
        terminal_observation("SessionStart", SESSION_START, &no_ids),
        Some(ChildObservation::Started {
            native_id: SESSION.to_string()
        })
    );
}

/// A clear that the person types is the program's own: its next hook is a start with the source `clear`, under a new session.
#[test]
fn a_session_start_after_a_typed_clear_is_a_new_conversation_and_no_new_agent() {
    let payload =
        r#"{"hook_event_name":"SessionStart","session_id":"new-session","source":"clear"}"#;
    assert_eq!(
        terminal_observation("SessionStart", payload, &no_ids),
        Some(ChildObservation::Cleared {
            native_id: Some("new-session".to_string())
        })
    );
}

/// A hook whose output Claude takes as context prints the guidance under that hook's event name; one it does not read prints nothing.
#[test]
fn a_hook_that_claude_takes_context_from_prints_it_and_another_prints_nothing() {
    let printed = hook_answer_with("SessionStart", "be brief");
    let doc = Json::parse(&String::from_utf8(printed).unwrap()).unwrap();
    let out = doc.get("hookSpecificOutput").unwrap();
    assert_eq!(
        out.get("additionalContext").and_then(Json::as_str),
        Some("be brief")
    );
    assert_eq!(
        out.get("hookEventName").and_then(Json::as_str),
        Some("SessionStart")
    );
    assert!(hook_answer_with("Stop", "be brief").is_empty());
    let after_tool = hook_answer_with("PostToolUse", "be brief");
    assert!(String::from_utf8(after_tool)
        .unwrap()
        .contains("\"hookEventName\":\"PostToolUse\""));
}

/// A start after a clear or a compaction has lost what hooks gave; a plain start, and any other hook, has not.
#[test]
fn a_clear_and_a_compaction_lose_what_hooks_gave_and_a_plain_start_loses_nothing() {
    let start = |source: &str| {
        format!(r#"{{"hook_event_name":"SessionStart","session_id":"s","source":"{source}"}}"#)
    };
    assert!(context_lost("SessionStart", &start("clear")));
    assert!(
        context_lost("SessionStart", &start("compact")),
        "measured: Claude Code 2.1.358 only summarises what a hook gave when it compacts"
    );
    assert!(!context_lost("SessionStart", &start("startup")));
    assert!(!context_lost(
        "Stop",
        r#"{"hook_event_name":"Stop","session_id":"s","source":"clear"}"#
    ));
}

fn no_ids(_: &str) -> Vec<String> {
    Vec::new()
}

/// A prompt hook begins a turn, naming the messages the reader finds in the prompt's text, and none for a prompt the person typed.
#[test]
fn a_prompt_is_the_beginning_of_a_turn_and_names_the_messages_that_the_reader_finds_in_its_text() {
    let seen = std::cell::RefCell::new(Vec::new());
    let reader = |prompt: &str| {
        seen.borrow_mut().push(prompt.to_owned());
        vec!["m7".to_owned()]
    };
    assert_eq!(
        terminal_observation("UserPromptSubmit", USER_PROMPT_SUBMIT, &reader),
        Some(ChildObservation::TurnStarted {
            message_ids: vec!["m7".to_owned()]
        })
    );
    assert_eq!(*seen.borrow(), ["Run the shell command: echo hi"]);
    // A prompt that the person typed: the reader finds none.
    assert_eq!(
        terminal_observation("UserPromptSubmit", USER_PROMPT_SUBMIT, &no_ids),
        Some(ChildObservation::TurnStarted {
            message_ids: Vec::new()
        })
    );
}

/// A Stop hook ends a turn, answered with what the agent said last and under its session.
#[test]
fn a_stop_is_the_end_of_a_turn_with_what_the_agent_said_last() {
    assert_eq!(
        terminal_observation("Stop", STOP, &no_ids),
        Some(ChildObservation::TurnEnded {
            message_ids: Vec::new(),
            outcome: TurnOutcome::Answered {
                answer: "The command `echo hi` ran and printed `hi`.".to_string(),
                native_id: Some(SESSION.to_string()),
            }
        })
    );
}

/// A StopFailure hook ends a turn failed, of the class its error names and with its details.
#[test]
fn a_failed_stop_is_a_failed_turn_of_the_class_its_error_names() {
    let payload = r#"{"session_id":"s","hook_event_name":"StopFailure","error":"rate_limit","error_details":"429 too many"}"#;
    let Some(ChildObservation::TurnEnded {
        outcome: TurnOutcome::Failed { class, detail, .. },
        ..
    }) = terminal_observation("StopFailure", payload, &no_ids)
    else {
        panic!("a failed turn");
    };
    assert_eq!(class, FailureClass::RateLimited);
    assert_eq!(detail, "429 too many");
}

/// The event a hook was called for stands when its payload names none.
#[test]
fn the_event_the_hook_was_called_for_stands_when_the_payload_names_none() {
    assert!(matches!(
        terminal_observation("Stop", r#"{"session_id":"s"}"#, &no_ids),
        Some(ChildObservation::TurnEnded { .. })
    ));
}

/// A hook that is no observation, and a payload that is no JSON, say nothing.
#[test]
fn other_hooks_and_payloads_that_are_no_json_say_nothing() {
    assert_eq!(
        terminal_observation("PreToolUse", r#"{"session_id":"s"}"#, &no_ids),
        None
    );
    assert_eq!(terminal_observation("Stop", "not json", &no_ids), None);
}
