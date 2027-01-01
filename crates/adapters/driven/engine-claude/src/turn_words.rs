//! What one line of a program's own words says of a turn, for the run (the page Runs, "Its reactor"; the lid layer "The agent's
//! reactor without a ledger", section 3). Pure and without state: it asks nobody whether a turn runs, and keeps no queue. The run's
//! fold says what a word means in its time (an echo outside a turn is nothing; an `Idle` for a turn that is over is nothing).
//!
//! Measured with Claude Code 2.1.358 (the lines of the tests are real ones, the content of the messages and every path left out).

use agent_feed_port::MessageDelivery;
use engine_ports::{FailureClass, TurnOutcome, TurnWord};
use surface_ports::Json;

/// The words claude's `result` holds for a prompt that a hook blocked (28 December, 2.1.358, Haiku): no echo comes with it.
const BLOCKED_BY_HOOK: [&str; 2] = ["operation blocked by hook", "operation stopped by hook"];

/// The prefix of the `terminal_reason` of a turn that was cut.
const ABORTED: &str = "aborted_";

fn text(doc: &Json, key: &str) -> String {
    doc.get(key)
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn named(doc: &Json) -> Option<String> {
    Some(text(doc, "session_id")).filter(|s| !s.is_empty())
}

fn strings(doc: &Json, key: &str) -> Vec<String> {
    doc.get(key)
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .filter_map(Json::as_str)
        .map(str::to_owned)
        .collect()
}

/// The word of one line of a child's stdout, none for a line that says nothing of a turn.
pub fn child_word(line: &str) -> Option<TurnWord> {
    let doc = Json::parse(line).ok()?;
    let native_id = named(&doc);
    match doc.get("type").and_then(Json::as_str)? {
        "system" if text(&doc, "subtype") == "init" => Some(TurnWord::Started {
            message_ids: strings(&doc, "user_message_uuids"),
            prompt_id: String::new(),
            native_id,
        }),
        "user" if matches!(doc.get("isReplay"), Some(Json::Bool(true))) => {
            let message_id = text(&doc, "uuid");
            (!message_id.is_empty()).then_some(TurnWord::Echoed { message_id })
        }
        "result" => Some(child_end(&doc, native_id)),
        // Only a refusal is a limit: `allowed` (and a warning) is the program saying how much of a window is used.
        "rate_limit_event" => {
            let info = doc.get("rate_limit_info");
            (info.and_then(|i| i.get("status")).and_then(Json::as_str) == Some("rejected")).then(
                || TurnWord::Limit {
                    resets_at: match info.and_then(|i| i.get("resetsAt")) {
                        Some(Json::Number(n)) => n.parse::<u64>().ok(),
                        _ => None,
                    },
                },
            )
        }
        _ => None,
    }
}

fn child_end(result: &Json, native_id: Option<String>) -> TurnWord {
    let failed = matches!(result.get("is_error"), Some(Json::Bool(true)));
    let said = text(result, "result");
    let reason = text(result, "terminal_reason");
    let execution_error = failed
        && text(result, "subtype") == "error_during_execution"
        && crate::stream::class_of(result) == FailureClass::EngineError;
    let blocked = !failed && {
        let said = said.to_lowercase();
        BLOCKED_BY_HOOK.iter().any(|words| said.contains(words))
    };
    let outcome = if reason.starts_with(ABORTED) {
        TurnOutcome::Cut {
            native_id,
            output: said,
            exited: false,
        }
    } else if blocked {
        TurnOutcome::Failed {
            class: FailureClass::EngineError,
            detail: format!("the message was refused, and not taken: {said}"),
            native_id,
        }
    } else if failed {
        TurnOutcome::Failed {
            class: crate::stream::class_of(result),
            detail: said,
            native_id,
        }
    } else {
        TurnOutcome::Answered {
            answer: said,
            native_id,
        }
    };
    TurnWord::Ended {
        message_ids: strings(result, "user_message_uuids"),
        prompt_id: String::new(),
        during_execution: execution_error && !reason.starts_with(ABORTED),
        outcome,
    }
}

/// The failure class of a turn that the program ended with a failure: `error` is the program's own word for it.
fn class_of(error: &str) -> FailureClass {
    match error {
        "rate_limit" => FailureClass::RateLimited,
        "authentication_failed" | "billing_error" => FailureClass::CredentialRefused,
        _ => FailureClass::EngineError,
    }
}

/// The word of one hook of a terminal (`event` is the program's own name, `payload` its JSON), none for a hook that says nothing of a
/// turn's beginning or end. `ids_in` reads the ids of the messages in a prompt's text.
///
/// `Interrupt` (Esc) ends the turn of its `prompt_id` as cut: no `Stop` comes then (measured 5/5). `Notification` `idle_prompt` is the
/// program's own word that it has waited for input for about a minute.
pub fn terminal_word(
    event: &str,
    payload: &str,
    ids_in: &dyn Fn(&str) -> Vec<String>,
) -> Option<TurnWord> {
    let doc = Json::parse(payload).ok()?;
    let name = text(&doc, "hook_event_name");
    let native = if name.is_empty() { event } else { &name };
    let native_id = named(&doc);
    let prompt_id = text(&doc, "prompt_id");
    let ended = |outcome| TurnWord::Ended {
        message_ids: Vec::new(),
        prompt_id: prompt_id.clone(),
        outcome,
        during_execution: false,
    };
    match native {
        "UserPromptSubmit" => Some(TurnWord::Started {
            message_ids: ids_in(&text(&doc, "prompt")),
            prompt_id: prompt_id.clone(),
            native_id,
        }),
        "Stop" => Some(ended(TurnOutcome::Answered {
            answer: text(&doc, "last_assistant_message"),
            native_id,
        })),
        "StopFailure" => Some(ended(TurnOutcome::Failed {
            class: class_of(&text(&doc, "error")),
            detail: text(&doc, "error_details"),
            native_id,
        })),
        "Interrupt" => Some(ended(TurnOutcome::Cut {
            native_id,
            output: String::new(),
            exited: false,
        })),
        "Notification" if text(&doc, "notification_type") == "idle_prompt" => {
            Some(TurnWord::Idle { prompt_id })
        }
        _ => None,
    }
}

/// claude's priority for a message that waits for its own turn, behind the one that runs.
const PRIORITY_LATER: &str = "later";
/// claude's priority for a message read inside the turn in flight.
const PRIORITY_NEXT: &str = "next";
/// claude's priority for a message that ends the turn in flight at its next point.
const PRIORITY_NOW: &str = "now";

/// The line that gives claude a message with this id (the `uuid` a turn's `result` names it by), text and delivery. A wake is `later`:
/// it gets its own turn whatever runs (measured 3/3), and it is never refused; a steer is read inside the turn (`next`); an urgent
/// message and an interrupt end the turn at its next point (`now`).
pub fn message_line(id: &str, text: &str, delivery: MessageDelivery) -> String {
    let priority = match delivery {
        MessageDelivery::Wake => PRIORITY_LATER,
        MessageDelivery::Steer => PRIORITY_NEXT,
        MessageDelivery::Urgent | MessageDelivery::Interrupt => PRIORITY_NOW,
    };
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

/// The line that asks claude to cut the turn that runs. A second one meets an idle program and does nothing (measured 3/3).
pub fn interrupt_line() -> String {
    Json::object([
        ("type", Json::text("control_request")),
        ("request_id", Json::text("ctxloom-interrupt")),
        (
            "request",
            Json::object([("subtype", Json::text("interrupt"))]),
        ),
    ])
    .compact()
}

#[cfg(test)]
#[path = "turn_words.test.rs"]
mod tests;
