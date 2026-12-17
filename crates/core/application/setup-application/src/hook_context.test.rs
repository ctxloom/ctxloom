//! What a primary's hooks carry: ONE daemon call per hook (the lean hook
//! RPC), which carries what the session is owed and no message; a prompt's
//! hook is told apart from a tool call's, and no prompt is ever blocked.

use std::sync::{Arc, Mutex};

use crate::fakes::{world, Asked, Inbox, CONFIG};

const HARP: &str = "amber-quiet-heron";

/// The setup, its hooks reaching a daemon that answers `owed` (`None`: no
/// daemon answered), with each call a hook made.
fn asking(owed: Option<&str>) -> (crate::Setup, Asked) {
    let inbox = Inbox {
        answers: owed.is_some(),
        owed: owed.unwrap_or_default().to_string(),
        asked: Arc::new(Mutex::new(Vec::new())),
    };
    let asked = Arc::clone(&inbox.asked);
    (
        world(CONFIG).setup.with_hook_contexts(Box::new(inbox)),
        asked,
    )
}

fn prompt(setup: &crate::Setup, text: &str) -> hook_relay::HookAnswer {
    let payload = serde_json::json!({ "prompt": text }).to_string();
    setup
        .execute_hook("claude-code", "UserPromptSubmit", &payload, HARP)
        .unwrap()
}

/// A prompt carries what the session is owed, in one call that says it is a
/// prompt's, and is never blocked, whatever it says.
#[test]
fn a_prompt_carries_what_is_owed_in_one_call_and_is_never_blocked() {
    let (setup, asked) = asking(Some("re-assembled"));
    for text in ["go on", "ctxloom: wake 0123456789abcdef"] {
        let answered = prompt(&setup, text);
        assert_eq!(answered.stdout, "context=re-assembled;notice=\n", "{text}");
    }
    let asked = asked.lock().unwrap();
    assert_eq!(
        *asked,
        [
            ("UserPromptSubmit".to_string(), true, 10_000),
            ("UserPromptSubmit".to_string(), true, 10_000),
        ],
        "one call per hook"
    );
}

/// A tool call's one call says it is no prompt's, and carries the owed
/// context after the skill mates line.
#[test]
fn a_tool_call_asks_once_as_no_prompt() {
    let (setup, asked) = asking(Some("re-assembled"));
    let out = setup
        .execute_hook("claude-code", "PostToolUse", r#"{"skill":"admit"}"#, HARP)
        .unwrap()
        .stdout;
    assert!(
        out.contains("Skill admit completed"),
        "the mates line: {out}"
    );
    assert!(out.contains("re-assembled"), "{out}");
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1, "one call per hook");
    assert_eq!(
        (asked[0].0.as_str(), asked[0].1),
        ("PostToolUse", false),
        "a tool call is no prompt's"
    );
}

/// With no daemon answering a prompt goes on as ever, carrying nothing.
#[test]
fn with_no_daemon_a_prompt_goes_on() {
    let (setup, _) = asking(None);
    assert_eq!(prompt(&setup, "go on").stdout, "context=;notice=\n");
}
