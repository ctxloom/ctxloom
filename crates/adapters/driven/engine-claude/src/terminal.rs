//! What a terminal session's hooks say of its turns. On a terminal nobody reads a stream: the program calls ctxloom's hooks, and a
//! run learns that its agent is up, that a turn began and that it ended from them alone. This reads one hook's payload into the
//! observation a child's stream gives for the same thing, so the run has one vocabulary for both.
//!
//! A hook names no message: a turn on a terminal is a prompt, and which ctxloom message it was is for the run's body to tell
//! (the oldest that no turn has taken).

use engine_ports::{ChildObservation, FailureClass, TurnOutcome};
use surface_ports::Json;

fn text(doc: &Json, key: &str) -> String {
    doc.get(key)
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_string()
}

/// The failure class of a turn that the program ended with a failure: `error` is the program's own word for it.
fn class_of(error: &str) -> FailureClass {
    match error {
        "rate_limit" => FailureClass::RateLimited,
        "authentication_failed" | "billing_error" => FailureClass::CredentialRefused,
        _ => FailureClass::EngineError,
    }
}

/// What the hook `event` (the program's own name for it: `SessionStart`, `UserPromptSubmit`, `Stop`, `StopFailure`) with `payload`
/// says of the session, or none for a hook that says nothing of a session's life or turns.
pub fn terminal_observation(
    event: &str,
    payload: &str,
    ids_in: &dyn Fn(&str) -> Vec<String>,
) -> Option<ChildObservation> {
    let doc = Json::parse(payload).ok()?;
    let named = text(&doc, "hook_event_name");
    let native = if named.is_empty() { event } else { &named };
    let session = text(&doc, "session_id");
    let native_id = Some(session.clone()).filter(|s| !s.is_empty());
    match native {
        // A clear that the person types: the program goes on, in a new conversation under a new session.
        "SessionStart" if text(&doc, "source") == "clear" => Some(ChildObservation::Cleared {
            native_id: native_id.clone(),
        }),
        "SessionStart" => Some(ChildObservation::Started { native_id: session }),
        // The hook carries the prompt's text, and so which messages stand in it: `ids_in` reads them (the one place that writes the
        // id in a message reads it). A prompt the person typed holds none. One hook for each message, also of messages that are joined
        // in one turn; a message that is read inside a running turn (steer) may have no hook, and is then in no prompt.
        "UserPromptSubmit" => Some(ChildObservation::TurnStarted {
            message_ids: ids_in(&text(&doc, "prompt")),
        }),
        "Stop" => Some(ChildObservation::TurnEnded {
            message_ids: Vec::new(),
            outcome: TurnOutcome::Answered {
                answer: text(&doc, "last_assistant_message"),
                native_id,
            },
        }),
        "StopFailure" => Some(ChildObservation::TurnEnded {
            message_ids: Vec::new(),
            outcome: TurnOutcome::Failed {
                class: class_of(&text(&doc, "error")),
                detail: text(&doc, "error_details"),
                native_id,
            },
        }),
        _ => None,
    }
}

/// Whether this hook says that the conversation lost what hooks had given it: a session that starts again after a clear that the person
/// typed, or after a compaction. Claude Code keeps its own system prompt through both, and summarises or drops what hooks added.
pub fn context_lost(event: &str, payload: &str) -> bool {
    let Ok(doc) = Json::parse(payload) else {
        return false;
    };
    let named = text(&doc, "hook_event_name");
    let native = if named.is_empty() { event } else { &named };
    native == "SessionStart" && matches!(text(&doc, "source").as_str(), "clear" | "compact")
}

/// What a hook prints to give the conversation a text, as Claude Code reads it: `additionalContext` of the hook's own output. Only the
/// hooks that Claude takes it from (a session's start, a prompt) carry it; for another the answer is empty.
pub fn hook_answer_with(event: &str, context: &str) -> Vec<u8> {
    match event {
        "SessionStart" | "UserPromptSubmit" => Json::object([(
            "hookSpecificOutput",
            Json::object([
                ("hookEventName", Json::text(event)),
                ("additionalContext", Json::text(context)),
            ]),
        )])
        .compact()
        .into_bytes(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
#[path = "terminal.test.rs"]
mod tests;
