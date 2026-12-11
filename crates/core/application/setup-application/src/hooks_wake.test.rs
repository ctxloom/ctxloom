//! A primary's hooks deliver its pending messages (the terminal wake, owner
//! ruling 2026-11-18), in ONE daemon call (the lean hook RPC): the prompt's
//! wakes; a tool call's delivers none (a primary takes no
//! steer); a stale wake line is blocked, a human's prompt never.

use std::sync::{Arc, Mutex};

use crate::fakes::{world, Asked, Inbox, CONFIG};
use crate::HookMessage;

const HARP: &str = "amber-quiet-heron";
const NONCE: &str = "0123456789abcdef";

fn message(id: &str, delivery: &str, text: &str) -> HookMessage {
    HookMessage {
        id: id.to_string(),
        delivery: delivery.to_string(),
        text: text.to_string(),
        sender: String::new(),
        in_reply_to: None,
    }
}

/// The setup, its hooks reaching `pending` (`None`: no daemon answered).
fn hooked(pending: Option<Vec<HookMessage>>) -> crate::Setup {
    asking(pending).0
}

/// [`hooked`], with each call a hook made.
fn asking(pending: Option<Vec<HookMessage>>) -> (crate::Setup, Asked) {
    let inbox = Inbox {
        pending: Mutex::new(pending),
        ..Inbox::default()
    };
    let asked = Arc::clone(&inbox.asked);
    (
        world(CONFIG).setup.with_hook_contexts(Box::new(inbox)),
        asked,
    )
}

fn answer(setup: &crate::Setup, text: &str) -> hook_relay::HookAnswer {
    let payload = serde_json::json!({ "prompt": text }).to_string();
    setup
        .execute_hook("claude-code", "UserPromptSubmit", &payload, HARP)
        .unwrap()
}

fn prompt(setup: &crate::Setup, text: &str) -> String {
    answer(setup, text).stdout
}

fn mixed() -> Vec<HookMessage> {
    vec![
        message("m1", "wake", "the tests pass"),
        message("m2", "steer", "stop and rebase"),
        message("m3", "wake", "child kid finished its turn"),
    ]
}

/// Tests that a human's prompt carries the wakes, each in an element with its
/// id, and not the steer (a tool call's); it is never blocked, and the hook
/// asks the daemon once, with no wake, and acknowledges nothing afterwards.
#[test]
fn a_prompt_carries_the_informs_and_wakes_in_one_call() {
    let (setup, asked) = asking(Some(mixed()));
    let out = answer(&setup, "go on").stdout;
    assert!(
        out.contains(
            r#"<message id="m1" from="the user" delivery="wake">the tests pass</message>"#
        ),
        "{out}"
    );
    assert!(
        out.contains(
            r#"<message id="m3" from="the user" delivery="wake">child kid finished its turn</message>"#
        ),
        "{out}"
    );
    assert!(
        !out.contains("stop and rebase"),
        "a steer is a tool call's: {out}"
    );
    assert!(!out.contains(";block="), "{out}");
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1, "one call per hook");
    assert_eq!(asked[0].3, "", "a human's prompt is no wake");
}

/// Tests that a prompt that IS a wake line carries what it woke the session
/// for, is not blocked, and hands its nonce to the daemon's call, which
/// redeems it there (the hook sends no ack).
#[test]
fn a_wake_line_carries_what_waits_and_hands_its_nonce_to_the_daemon() {
    let (setup, asked) = asking(Some(mixed()));
    let answered = answer(&setup, &run_ports::wake_line(NONCE));
    assert!(answered.stdout.contains("child kid finished its turn"));
    assert!(!answered.stdout.contains(";block="), "{}", answered.stdout);
    let asked = asked.lock().unwrap();
    assert_eq!(asked.len(), 1, "one call, no ack after it");
    assert_eq!(asked[0].3, NONCE);
}

/// Tests that a stale wake line (nothing waits for it) is blocked, so no
/// model call is spent on it, and that its nonce still went to the daemon's
/// call, which redeems it.
#[test]
fn a_stale_wake_line_is_blocked_and_its_nonce_still_reaches_the_daemon() {
    let (setup, asked) = asking(Some(vec![message("m2", "steer", "x")]));
    let answered = answer(&setup, &run_ports::wake_line(NONCE));
    assert!(answered.stdout.contains(";block="), "{}", answered.stdout);
    assert!(answered.stdout.starts_with("context=;"));
    assert_eq!(asked.lock().unwrap()[0].3, NONCE);
}

/// Tests that a human's prompt is never blocked: with nothing waiting it is
/// answered silence, even when it quotes a wake line.
#[test]
fn a_human_prompt_with_nothing_waiting_is_never_blocked() {
    let setup = hooked(Some(Vec::new()));
    let quoting = format!("why did I see {}?", run_ports::wake_line(NONCE));
    for text in ["go on", quoting.as_str()] {
        let answered = answer(&setup, text);
        assert_eq!(answered.stdout, "context=;notice=\n", "{text}");
    }
}

/// Tests that with no daemon answering a human's prompt goes on as ever, and
/// a wake line, which carries nothing for the model, is blocked.
#[test]
fn with_no_daemon_a_prompt_goes_on_and_a_wake_line_is_blocked() {
    let setup = hooked(None);
    assert_eq!(prompt(&setup, "go on"), "context=;notice=\n");
    assert!(prompt(&setup, &run_ports::wake_line(NONCE)).contains(";block="));
}

/// Tests that a tool call delivers no message (it would deliver a steer, and
/// a primary is offered none; a child's are fed as turns): its one call asks
/// for no delivery and carries the owed context alone, the skill mates line
/// is answered as ever, and a prompt asks for its wakes, in one call too.
#[test]
fn a_tool_call_asks_for_no_messages_and_delivers_none() {
    let (setup, asked) = asking(Some(mixed()));
    let out = setup
        .execute_hook("claude-code", "PostToolUse", r#"{"skill":"admit"}"#, HARP)
        .unwrap()
        .stdout;
    assert!(
        out.contains("Skill admit completed"),
        "the mates line: {out}"
    );
    assert!(!out.contains("stop and rebase"), "{out}");
    assert!(!out.contains("the tests pass"), "{out}");
    prompt(&setup, "go on");
    let asked = asked.lock().unwrap();
    let calls: Vec<(&str, Vec<String>)> = asked
        .iter()
        .map(|(hook, deliveries, _, _)| (hook.as_str(), deliveries.clone()))
        .collect();
    assert_eq!(
        calls,
        [
            ("PostToolUse", Vec::new()),
            ("UserPromptSubmit", vec!["wake".to_string()]),
        ],
        "one call per hook"
    );
}
