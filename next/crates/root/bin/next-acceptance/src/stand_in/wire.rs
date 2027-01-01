//! The lines claude writes on its stdout in stream-json, as engine-claude reads them. Each builder follows a line recorded from the
//! real program (`engine-claude/src/fixtures/child_*.jsonl`, 2026-11-10, claude 2.1.3xx) and says in its doc where it does not.

use serde_json::{json, Value};

/// `system/init`, as recorded. Every turn begins with one, and it names the messages that the turn takes (measured, 2.1.358: 130 of
/// 130); a turn of its own, say after a background command, names none.
pub fn init(session: &str, cwd: &str, takes: &[String]) -> Value {
    let mut line = json!({"type":"system","subtype":"init","cwd":cwd,"session_id":session,"tools":["Bash"],"mcp_servers":[],
           "model":"claude-haiku-5-5","permissionMode":"default"});
    if !takes.is_empty() {
        line["user_message_uuids"] = json!(takes);
    }
    line
}

/// The echo of a user message that began a turn or joined one (`--replay-user-messages`), as recorded.
pub fn echo(session: &str, uuid: Option<&str>, text: &str) -> Value {
    let mut line = json!({"type":"user","message":{"role":"user","content":text},"session_id":session,
                          "parent_tool_use_id":null,"isReplay":true});
    if let Some(uuid) = uuid {
        line["uuid"] = Value::from(uuid);
    }
    line
}

/// A piece of text written by the model, as recorded (`content_block_delta` with a `text_delta`).
pub fn text_delta(session: &str, text: &str) -> Value {
    json!({"type":"stream_event","event":{"type":"content_block_delta","index":1,
           "delta":{"type":"text_delta","text":text}},"session_id":session,"parent_tool_use_id":null})
}

/// The end of a turn that went well, as recorded; `answered` is claude's `user_message_uuids` (assumed: the key is the one
/// engine-claude reads, whose recorded values it was written from).
pub fn result_success(session: &str, text: &str, answered: &[String]) -> Value {
    let mut line = json!({"type":"result","subtype":"success","is_error":false,"duration_ms":1,"num_turns":1,
                          "result":text,"stop_reason":"end_turn","session_id":session,"terminal_reason":"completed"});
    if !answered.is_empty() {
        line["user_message_uuids"] = json!(answered);
    }
    line
}

/// A turn that ended in an API failure, as recorded (`stream_rate_limited.jsonl`: 429; `stream_credential_refused.jsonl`: 401).
pub fn result_failure(session: &str, status: u32, text: &str) -> Value {
    json!({"type":"result","subtype":"success","is_error":true,"api_error_status":status,"duration_ms":1,"num_turns":1,
           "result":text,"stop_reason":null,"session_id":session,"terminal_reason":"completed"})
}

/// The answer to an interrupt, as recorded.
pub fn interrupt_answered(request_id: &str) -> Value {
    json!({"type":"control_response","response":{"subtype":"success","request_id":request_id,
           "response":{"still_queued":[]}}})
}

/// What an interrupted turn writes, in order, as recorded: the user line that says so, and the result. `in_tool` is the
/// recorded difference: a turn cut in a running tool says `aborted_tools`, one cut while writing says `aborted_streaming`.
pub fn interrupted(session: &str, in_tool: bool) -> Vec<Value> {
    vec![
        json!({"type":"user","message":{"role":"user","content":[{"type":"text","text":"[Request interrupted by user]"}]},
               "parent_tool_use_id":null,"session_id":session}),
        json!({"type":"result","subtype":"error_during_execution","is_error":true,"num_turns":1,"session_id":session,
               "stop_reason":null,"terminal_reason": if in_tool {"aborted_tools"} else {"aborted_streaming"}}),
    ]
}

/// What `/clear` writes, as recorded in `child_clear.jsonl`: the reset, the new conversation's `init`, the empty result.
pub fn cleared(old: &str, new: &str, cwd: &str) -> Vec<Value> {
    vec![
        json!({"type":"conversation_reset","new_conversation_id":new,"trigger":"clear","session_id":old}),
        init(new, cwd, &[]),
        json!({"type":"result","subtype":"success","is_error":false,"num_turns":0,"result":"","session_id":new}),
    ]
}

/// The provider's usage limit, as `rate_limit_event` (recorded with status `allowed`; the `rejected` status and `resetsAt` as
/// the key of the time are assumed).
pub fn rate_limit(session: &str, resets_at_seconds: Option<u64>) -> Value {
    let mut info = json!({"status":"rejected","rateLimitType":"seven_day","isUsingOverage":false});
    if let Some(at) = resets_at_seconds {
        info["resetsAt"] = Value::from(at);
    }
    json!({"type":"rate_limit_event","rate_limit_info":info,"session_id":session})
}

/// A message that the program does not take. Not recorded: assumed.
pub fn refused(uuid: &str) -> Value {
    json!({"type":"system","subtype":"message_refused","uuid":uuid})
}
