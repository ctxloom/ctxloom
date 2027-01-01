//! The lines are those of real runs (Claude Code 2.1.358, `claude-haiku-5-5`): trimmed to what a word reads, no content and no path.

use engine_ports::{FailureClass, TurnOutcome};

use super::{child_word, terminal_word, TurnWord};

const SESSION: &str = "8bd43fd2-608b-4bf1-ae6f-776510a3bf95";
const M1: &str = "86f5e1f3-ce8a-4bb6-a896-144e96b6ae7a";
const M2: &str = "1247bc34-909e-4931-8357-34a7512e4d30";
const PROMPT: &str = "b3c07bf0-66b5-4095-a0cd-edc5511c866a";

fn ids(text: &str) -> Vec<String> {
    text.split("id=\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .map(str::to_owned)
        .collect()
}

fn init(names: &str) -> String {
    format!(
        r#"{{"type":"system","subtype":"init","session_id":"{SESSION}","model":"claude-haiku-5-5","permissionMode":"default"{names}}}"#
    )
}

fn echo(id: &str) -> String {
    format!(
        r#"{{"type":"user","message":{{"role":"user","content":"x"}},"session_id":"{SESSION}","parent_tool_use_id":null,"uuid":"{id}","timestamp":"2026-12-31T22:04:52.952Z","isReplay":true}}"#
    )
}

fn result(rest: &str) -> String {
    format!(
        r#"{{"type":"result","session_id":"{SESSION}","is_error":false,"subtype":"success","terminal_reason":"completed","api_error_status":null,"result":"ONE"{rest}}}"#
    )
}

#[test]
fn an_init_is_a_turn_that_began_and_names_what_it_took() {
    let line = init(&format!(r#","user_message_uuids":["{M1}","{M2}"]"#));
    assert_eq!(
        child_word(&line),
        Some(TurnWord::Started {
            message_ids: vec![M1.into(), M2.into()],
            prompt_id: String::new(),
            native_id: Some(SESSION.into()),
        })
    );
}

#[test]
fn an_init_without_ids_is_a_turn_of_the_programs_own() {
    assert_eq!(
        child_word(&init("")),
        Some(TurnWord::Started {
            message_ids: Vec::new(),
            prompt_id: String::new(),
            native_id: Some(SESSION.into()),
        })
    );
}

#[test]
fn the_echo_of_a_message_names_it_and_any_other_user_line_is_nothing() {
    assert_eq!(
        child_word(&echo(M1)),
        Some(TurnWord::Echoed {
            message_id: M1.into()
        })
    );
    // A tool's result is a user line too, and is no echo.
    let tool = format!(
        r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","content":"LARCH","is_error":false}}]}},"session_id":"{SESSION}","uuid":"{M2}"}}"#
    );
    assert_eq!(child_word(&tool), None);
}

#[test]
fn a_result_ends_the_turn_for_the_ids_it_names() {
    let line = result(&format!(r#","user_message_uuids":["{M1}"]"#));
    assert_eq!(
        child_word(&line),
        Some(TurnWord::Ended {
            message_ids: vec![M1.into()],
            prompt_id: String::new(),
            outcome: TurnOutcome::Answered {
                answer: "ONE".into(),
                native_id: Some(SESSION.into()),
            },
            during_execution: false,
        })
    );
}

#[test]
fn a_result_that_names_none_ends_the_turn_for_none() {
    let Some(TurnWord::Ended { message_ids, .. }) = child_word(&result("")) else {
        panic!("a result ends a turn");
    };
    assert!(message_ids.is_empty());
}

#[test]
fn an_aborted_turn_is_cut_and_an_execution_error_is_marked_for_the_run_to_judge() {
    let aborted = format!(
        r#"{{"type":"result","session_id":"{SESSION}","is_error":true,"subtype":"error_during_execution","terminal_reason":"aborted_tools","api_error_status":null,"result":null,"user_message_uuids":["{M1}"]}}"#
    );
    let Some(TurnWord::Ended {
        outcome,
        during_execution,
        ..
    }) = child_word(&aborted)
    else {
        panic!("a result ends a turn");
    };
    assert!(matches!(outcome, TurnOutcome::Cut { exited: false, .. }));
    assert!(!during_execution, "the program said it was cut itself");
    let unspoken = aborted.replace("aborted_tools", "other");
    let Some(TurnWord::Ended {
        outcome,
        during_execution,
        ..
    }) = child_word(&unspoken)
    else {
        panic!("a result ends a turn");
    };
    assert!(matches!(
        outcome,
        TurnOutcome::Failed {
            class: FailureClass::EngineError,
            ..
        }
    ));
    assert!(during_execution);
}

#[test]
fn an_api_error_keeps_its_class_and_is_no_execution_error() {
    let line = format!(
        r#"{{"type":"result","session_id":"{SESSION}","is_error":true,"subtype":"error_during_execution","terminal_reason":"other","api_error_status":429,"result":"slow down"}}"#
    );
    let Some(TurnWord::Ended {
        outcome,
        during_execution,
        ..
    }) = child_word(&line)
    else {
        panic!("a result ends a turn");
    };
    assert!(matches!(
        outcome,
        TurnOutcome::Failed {
            class: FailureClass::RateLimited,
            ..
        }
    ));
    assert!(!during_execution);
}

#[test]
fn a_result_that_says_a_hook_blocked_the_prompt_is_a_failed_end_that_took_nothing() {
    let line = result("").replace(
        "\"ONE\"",
        "\"UserPromptSubmit operation blocked by hook: no\"",
    );
    let Some(TurnWord::Ended { outcome, .. }) = child_word(&line) else {
        panic!("a result ends a turn");
    };
    assert!(
        matches!(outcome, TurnOutcome::Failed { class: FailureClass::EngineError, ref detail, .. } if detail.contains("refused"))
    );
}

#[test]
fn lines_that_say_nothing_of_a_turn_say_nothing() {
    for line in [
        format!(r#"{{"type":"command_lifecycle","command_uuid":"{M1}","state":"queued"}}"#),
        format!(r#"{{"type":"system","subtype":"task_started","task_id":"by0jaoqlp"}}"#),
        r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed"}}"#.to_owned(),
        "not json at all".to_owned(),
        String::new(),
    ] {
        assert_eq!(child_word(&line), None, "{line}");
    }
}

fn hook(name: &str, rest: &str) -> String {
    format!(
        r#"{{"session_id":"{SESSION}","prompt_id":"{PROMPT}","hook_event_name":"{name}"{rest}}}"#
    )
}

#[test]
fn a_prompt_begins_a_turn_with_the_ids_in_its_text_and_its_prompt_id() {
    let payload = hook(
        "UserPromptSubmit",
        &format!(r#","prompt":"<message id=\"{M1}\" from=\"a\">hi</message>""#),
    );
    assert_eq!(
        terminal_word("UserPromptSubmit", &payload, &ids),
        Some(TurnWord::Started {
            message_ids: vec![M1.into()],
            prompt_id: PROMPT.into(),
            native_id: Some(SESSION.into()),
        })
    );
}

#[test]
fn stop_and_stop_failure_end_the_turn_of_their_prompt() {
    let stop = hook(
        "Stop",
        r#","last_assistant_message":"ONE","stop_hook_active":false"#,
    );
    assert_eq!(
        terminal_word("Stop", &stop, &ids),
        Some(TurnWord::Ended {
            message_ids: Vec::new(),
            prompt_id: PROMPT.into(),
            outcome: TurnOutcome::Answered {
                answer: "ONE".into(),
                native_id: Some(SESSION.into()),
            },
            during_execution: false,
        })
    );
    let failed = hook(
        "StopFailure",
        r#","error":"rate_limit","error_details":"x""#,
    );
    let Some(TurnWord::Ended {
        prompt_id, outcome, ..
    }) = terminal_word("StopFailure", &failed, &ids)
    else {
        panic!("a failed stop ends the turn");
    };
    assert_eq!(prompt_id, PROMPT);
    assert!(matches!(
        outcome,
        TurnOutcome::Failed {
            class: FailureClass::RateLimited,
            ..
        }
    ));
}

#[test]
fn an_interrupt_ends_the_turn_of_its_prompt_as_cut() {
    let payload = hook(
        "Interrupt",
        r#","source":"user","reason":"stop","via":"terminal""#,
    );
    assert_eq!(
        terminal_word("Interrupt", &payload, &ids),
        Some(TurnWord::Ended {
            message_ids: Vec::new(),
            prompt_id: PROMPT.into(),
            outcome: TurnOutcome::Cut {
                native_id: Some(SESSION.into()),
                output: String::new(),
                exited: false,
            },
            during_execution: false,
        })
    );
}

#[test]
fn only_the_idle_prompt_notification_is_a_word_of_the_turns_end() {
    let idle = hook(
        "Notification",
        r#","message":"Claude is waiting for your input","notification_type":"idle_prompt""#,
    );
    assert_eq!(
        terminal_word("Notification", &idle, &ids),
        Some(TurnWord::Idle {
            prompt_id: PROMPT.into()
        })
    );
    let other = hook(
        "Notification",
        r#","message":"needs permission","notification_type":"permission_prompt""#,
    );
    assert_eq!(terminal_word("Notification", &other, &ids), None);
}

#[test]
fn a_hook_that_says_nothing_of_a_turn_says_nothing() {
    for (event, rest) in [
        ("SessionStart", r#","source":"startup""#),
        ("PreToolUse", r#","tool_name":"Bash""#),
        ("MessageDisplay", r#","final":true"#),
    ] {
        assert_eq!(
            terminal_word(event, &hook(event, rest), &ids),
            None,
            "{event}"
        );
    }
    assert_eq!(terminal_word("Stop", "not json", &ids), None);
}

#[test]
fn a_rejected_rate_limit_is_a_limit_and_an_allowed_one_says_nothing() {
    let rejected = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected","resetsAt":1798759200,"rateLimitType":"five_hour"},"session_id":"8bd43fd2-608b-4bf1-ae6f-776510a3bf95"}"#;
    assert_eq!(
        child_word(rejected),
        Some(TurnWord::Limit {
            resets_at: Some(1_798_759_200)
        })
    );
    let unsaid = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"rejected"}}"#;
    assert_eq!(
        child_word(unsaid),
        Some(TurnWord::Limit { resets_at: None })
    );
    let allowed = r#"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed","resetsAt":1798759200}}"#;
    assert_eq!(child_word(allowed), None);
}

#[test]
fn a_message_is_written_under_its_id_with_the_priority_of_its_way() {
    use super::{interrupt_line, message_line};
    use agent_feed_port::MessageDelivery as D;
    let parsed = |way| {
        let line = message_line(M1, "words", way);
        surface_ports::Json::parse(&line).expect("a line of JSON")
    };
    for (way, priority) in [
        (D::Wake, "later"),
        (D::Steer, "next"),
        (D::Urgent, "now"),
        (D::Interrupt, "now"),
    ] {
        let line = parsed(way);
        assert_eq!(line.get("uuid").and_then(|j| j.as_str()), Some(M1));
        assert_eq!(
            line.get("priority").and_then(|j| j.as_str()),
            Some(priority)
        );
        assert_eq!(line.get("type").and_then(|j| j.as_str()), Some("user"));
    }
    let cut = surface_ports::Json::parse(&interrupt_line()).expect("a line of JSON");
    assert_eq!(
        cut.get("type").and_then(|j| j.as_str()),
        Some("control_request")
    );
    assert_eq!(
        cut.get("request")
            .and_then(|r| r.get("subtype"))
            .and_then(|j| j.as_str()),
        Some("interrupt")
    );
}
