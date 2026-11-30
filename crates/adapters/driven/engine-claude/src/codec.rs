//! Claude's hook wire in the port's terms (Go's `hookcodec.go`): the JSON
//! claude writes to a hook's stdin, decoded, and the JSON it reads back from
//! stdout, encoded.

use std::collections::BTreeMap;

use surface_ports::tool_view;
use surface_ports::{
    HookCodec, HookEvent, HookResponse, Json, MessageDisplay, SurfaceError, ToolCall, ToolStatus,
};

use crate::NAME;

/// Claude's hook wire.
#[derive(Default)]
pub struct Codec;

/// The unified event for a native one; a name not listed is carried verbatim.
fn unified(native: &str) -> String {
    match native {
        "PreToolUse" => "pre_tool",
        "PostToolUse" => "post_tool",
        "SessionStart" => "session_start",
        "SessionEnd" => "session_end",
        "Stop" => "turn_end",
        "UserPromptSubmit" => "turn_start",
        "PermissionRequest" => "permission_ask",
        "PostToolBatch" => "post_tool_batch",
        "MessageDisplay" => "message_display",
        "PostToolUseFailure" => "post_tool_failure",
        "StopFailure" => "turn_failure",
        "SubagentStart" => "subagent_start",
        "SubagentStop" => "subagent_stop",
        "Notification" => "notification",
        "PermissionDenied" => "permission_denied",
        "Elicitation" => "elicitation",
        "ElicitationResult" => "elicitation_result",
        "UserPromptExpansion" => "prompt_expansion",
        "InstructionsLoaded" => "instructions_loaded",
        "TaskCreated" => "task_created",
        "TaskCompleted" => "task_completed",
        "PreCompact" => "compaction_before",
        "PostCompact" => "compaction_after",
        other => other,
    }
    .to_string()
}

/// The native event whose `hookSpecificOutput` carries context to the model,
/// by the unified events registered on them.
fn context_event(event: &str) -> Option<&'static str> {
    match event {
        "session_start" => Some("SessionStart"),
        "turn_start" => Some("UserPromptSubmit"),
        "post_tool" | "post_file_edit" => Some("PostToolUse"),
        _ => None,
    }
}

/// The events claude lets a hook block with a decision.
fn can_block(event: &str) -> bool {
    matches!(
        event,
        "turn_start" | "post_tool" | "post_file_edit" | "turn_end"
    )
}

fn text(doc: &Json, key: &str) -> String {
    doc.get(key)
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_string()
}

/// The skill a tool call ran: only claude's `Skill` tool counts, and its
/// input names the skill under `skill`.
fn skill_of(tool: &str, input: Option<&Json>) -> String {
    if tool != "Skill" {
        return String::new();
    }
    input
        .and_then(|i| i.get("skill"))
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_string()
}

/// The compact JSON of an optional document (empty when absent).
fn compact_of(doc: Option<&Json>) -> String {
    doc.map(compact).unwrap_or_default()
}

/// A tool response as text: claude spells it a string, or a document.
fn response_text(doc: Option<&Json>) -> String {
    match doc {
        None => String::new(),
        Some(d) => d.as_str().map_or_else(|| compact(d), str::to_string),
    }
}

/// The path a file tool's call touched (`claude-code.path`), and nothing else
/// of its input: the file tools' input can hold whole file contents. None for
/// any other tool.
fn touched_path(tool: &str, input: Option<&Json>) -> Option<String> {
    let field = match tool {
        "Read" | "Write" | "Edit" | "MultiEdit" => "file_path",
        "NotebookEdit" => "notebook_path",
        _ => return None,
    };
    input
        .and_then(|input| input.get(field))
        .and_then(Json::as_str)
        .filter(|path| !path.is_empty())
        .map(str::to_string)
}

/// The input's field `key` as text, empty when absent.
fn field(input: Option<&Json>, key: &str) -> String {
    input
        .and_then(|input| input.get(key))
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_string()
}

/// The ONE meaningful field of a tool's input, masked and cut (owner ruling
/// 2026-11-25): a command's first line, a search's pattern and path, a URL or
/// a query, a sub-agent's description. Empty for any other tool, and for the
/// file tools, which say their path alone.
fn summary_of(tool: &str, input: Option<&Json>) -> String {
    match tool {
        "Bash" => tool_view::summary_line(&field(input, "command")),
        "Grep" => tool_view::search_summary(&field(input, "pattern"), &field(input, "path"), true),
        "Glob" => tool_view::search_summary(&field(input, "pattern"), &field(input, "path"), false),
        "WebFetch" => tool_view::summary_line(&field(input, "url")),
        "WebSearch" => tool_view::summary_line(&field(input, "query")),
        "Task" | "Agent" => tool_view::summary_line(&field(input, "description")),
        _ => String::new(),
    }
}

/// The text of a tool's response: a string as it is, a document by the field
/// that holds what the tool printed (Bash's `stdout`, else its `stderr`).
fn output_of(doc: Option<&Json>) -> String {
    let Some(doc) = doc else {
        return String::new();
    };
    if let Some(text) = doc.as_str() {
        return text.to_string();
    }
    ["stdout", "stderr", "output", "content", "text"]
        .iter()
        .filter_map(|key| doc.get(key).and_then(Json::as_str))
        .find(|text| !text.trim().is_empty())
        .or_else(|| {
            doc.get("file")
                .and_then(|file| file.get("content"))
                .and_then(Json::as_str)
        })
        .unwrap_or_default()
        .to_string()
}

/// A command's exit code, where the response document gives one.
fn exit_of(tool: &str, doc: Option<&Json>) -> Option<i64> {
    if tool != "Bash" {
        return None;
    }
    ["exitCode", "exit_code", "returncode"]
        .iter()
        .find_map(|key| doc.and_then(|doc| doc.get(key)))
        .and_then(|code| code.pretty().parse().ok())
}

/// The engine data of one call (`claude-code.<name>`): the path a file tool
/// touched, the input's summary, the result's first lines and a command's
/// exit code. The summary and the result are masked before they are kept.
fn engine_data(
    tool: &str,
    input: Option<&Json>,
    response: Option<&Json>,
) -> BTreeMap<String, String> {
    let mut data = tool_view::engine_data(
        NAME,
        &summary_of(tool, input),
        &tool_view::result_lines(&output_of(response)),
        exit_of(tool, response),
    );
    if let Some(path) = touched_path(tool, input) {
        data.insert(format!("{NAME}.path"), path);
    }
    data
}

/// The calls of a PostToolBatch, in order.
fn tool_calls(doc: &Json) -> Vec<ToolCall> {
    doc.get("tool_calls")
        .and_then(Json::as_array)
        .map(|calls| {
            calls
                .iter()
                .map(|c| ToolCall {
                    tool: text(c, "tool_name"),
                    tool_use_id: text(c, "tool_use_id"),
                    input: compact_of(c.get("tool_input")),
                    response: response_text(c.get("tool_response")),
                    // Claude's hooks say nothing of how a call ended.
                    status: ToolStatus::Unspecified,
                    extra: engine_data(
                        &text(c, "tool_name"),
                        c.get("tool_input"),
                        c.get("tool_response"),
                    ),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The payload fields each capture-only event keeps as text
/// ([`HookEvent::details`]): scalars as written, a document compact.
const DETAIL_KEYS: &[(&str, &[&str])] = &[
    (
        "PostToolUseFailure",
        &["error", "is_interrupt", "duration_ms"],
    ),
    ("StopFailure", &["error", "error_details"]),
    ("SubagentStart", &["agent_type"]),
    ("SubagentStop", &["agent_type"]),
    ("Notification", &["message", "title", "notification_type"]),
    ("PermissionDenied", &[]),
    ("SessionEnd", &[]),
    (
        "Elicitation",
        &["mcp_server_name", "mode", "elicitation_id", "message"],
    ),
    (
        "ElicitationResult",
        &[
            "mcp_server_name",
            "mode",
            "elicitation_id",
            "action",
            "content",
        ],
    ),
    (
        "UserPromptExpansion",
        &[
            "expansion_type",
            "command_name",
            "command_args",
            "command_source",
        ],
    ),
    (
        "InstructionsLoaded",
        &[
            "file_path",
            "memory_type",
            "load_reason",
            "globs",
            "trigger_file_path",
            "parent_file_path",
        ],
    ),
    ("TaskCreated", &["task_id", "task_subject", "teammate_name"]),
    (
        "TaskCompleted",
        &["task_id", "task_subject", "teammate_name"],
    ),
    // details-table: one row a native event
];

fn details_of(native: &str, doc: &Json) -> BTreeMap<String, String> {
    let keys = DETAIL_KEYS
        .iter()
        .find(|(name, _)| *name == native)
        .map_or(&[][..], |(_, keys)| *keys);
    keys.iter()
        .filter_map(|key| {
            let value = doc.get(key)?;
            // A list of strings (a glob list) is one per line; any other
            // document compact.
            let text = value.as_str().map_or_else(
                || match value.as_array() {
                    Some(items) if items.iter().all(|i| i.as_str().is_some()) => items
                        .iter()
                        .filter_map(Json::as_str)
                        .collect::<Vec<_>>()
                        .join("\n"),
                    _ => compact(value),
                },
                str::to_string,
            );
            Some(((*key).to_string(), text))
        })
        .collect()
}

/// The piece of text a MessageDisplay shows; none for any other event.
fn message_display(native: &str, doc: &Json) -> Option<MessageDisplay> {
    if native != "MessageDisplay" {
        return None;
    }
    Some(MessageDisplay {
        turn_id: text(doc, "turn_id"),
        message_id: text(doc, "message_id"),
        index: doc
            .get("index")
            .and_then(|i| i.pretty().parse().ok())
            .unwrap_or_default(),
        is_final: matches!(doc.get("final"), Some(Json::Bool(true))),
        delta: text(doc, "delta"),
        ..Default::default()
    })
}

impl HookCodec for Codec {
    fn unified_event(&self, native: &str) -> String {
        unified(native)
    }

    fn decode(&self, event: &str, payload: &str) -> Result<HookEvent, SurfaceError> {
        let doc = Json::parse(payload).map_err(|detail| SurfaceError::Payload {
            engine: NAME.to_string(),
            detail,
        })?;
        let native = text(&doc, "hook_event_name");
        let tool = text(&doc, "tool_name");
        let input = doc.get("tool_input");
        let path = ["file_path", "notebook_path"]
            .iter()
            .find_map(|k| input.and_then(|i| i.get(k)).and_then(Json::as_str))
            .unwrap_or_default()
            .to_string();
        Ok(HookEvent {
            event: if native.is_empty() {
                event.to_string()
            } else {
                unified(&native)
            },
            native_session: text(&doc, "session_id"),
            transcript: text(&doc, "transcript_path"),
            source: text(&doc, "source"),
            prompt: text(&doc, "prompt"),
            skill: skill_of(&tool, input),
            tool_use_id: text(&doc, "tool_use_id"),
            agent_id: text(&doc, "agent_id"),
            details: details_of(&native, &doc),
            extra: match native.as_str() {
                // What the call was asked to do, masked, never its input.
                "PreToolUse" | "PermissionDenied" => engine_data(&tool, input, None),
                // ... and the first lines of why it failed, masked.
                "PostToolUseFailure" => {
                    let mut data = engine_data(&tool, input, None);
                    let lines = tool_view::result_lines(&text(&doc, "error"));
                    if !lines.is_empty() {
                        data.insert(format!("{NAME}.result"), lines);
                    }
                    data
                }
                // A failed turn's first lines of why, masked.
                "StopFailure" => tool_view::engine_data(
                    NAME,
                    "",
                    &tool_view::result_lines(&text(&doc, "error_details")),
                    None,
                ),
                // What it said, masked, one line.
                "Notification" => tool_view::engine_data(
                    NAME,
                    &tool_view::summary_line(&text(&doc, "message")),
                    "",
                    None,
                ),
                // What the server asked, masked, one line.
                "Elicitation" => tool_view::engine_data(
                    NAME,
                    &tool_view::summary_line(&text(&doc, "message")),
                    "",
                    None,
                ),
                _ => BTreeMap::new(),
            },
            tool,
            path,
            last_assistant_message: text(&doc, "last_assistant_message"),
            prompt_id: text(&doc, "prompt_id"),
            reason: text(&doc, "reason"),
            message: message_display(&native, &doc),
            tool_calls: tool_calls(&doc),
            trigger: text(&doc, "trigger"),
            compact_summary: text(&doc, "compact_summary"),
        })
    }

    fn encode(&self, event: &str, response: &HookResponse) -> Result<String, SurfaceError> {
        let mut members: Vec<(&str, Json)> = Vec::new();
        if response.block {
            if !can_block(event) {
                return Err(SurfaceError::Unsupported {
                    engine: NAME.to_string(),
                    what: format!("it cannot block {event} from a hook"),
                });
            }
            members.push(("decision", Json::text("block")));
            if !response.reason.is_empty() {
                members.push(("reason", Json::text(response.reason.as_str())));
            }
        }
        if !response.context.is_empty() {
            let native = context_event(event).ok_or_else(|| SurfaceError::Unsupported {
                engine: NAME.to_string(),
                what: format!("it carries no hook context on {event}"),
            })?;
            members.push((
                "hookSpecificOutput",
                Json::object([
                    ("hookEventName", Json::text(native)),
                    ("additionalContext", Json::text(response.context.as_str())),
                ]),
            ));
        }
        if !response.notice.is_empty() {
            members.push(("systemMessage", Json::text(response.notice.as_str())));
        }
        // One line, as claude reads it.
        Ok(format!("{}\n", compact(&Json::object(members))))
    }

    fn invoked_skills(&self, transcript: &str) -> Vec<String> {
        let mut seen = Vec::new();
        for line in transcript.lines() {
            let Ok(entry) = Json::parse(line) else {
                continue;
            };
            let main_thread = !matches!(entry.get("isSidechain"), Some(Json::Bool(true)));
            if !main_thread || entry.get("type").and_then(Json::as_str) != Some("assistant") {
                continue;
            }
            let Some(content) = entry
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(Json::as_array)
            else {
                continue;
            };
            for part in content {
                if part.get("type").and_then(Json::as_str) != Some("tool_use") {
                    continue;
                }
                let skill = skill_of(&text(part, "name"), part.get("input"));
                if !skill.is_empty() && !seen.contains(&skill) {
                    seen.push(skill);
                }
            }
        }
        seen
    }
}

/// The document on one line.
pub(crate) fn compact(doc: &Json) -> String {
    match doc {
        Json::Array(items) => {
            let parts: Vec<String> = items.iter().map(compact).collect();
            format!("[{}]", parts.join(","))
        }
        Json::Object(members) => {
            let parts: Vec<String> = members
                .iter()
                .map(|(k, v)| format!("{}:{}", Json::text(k.as_str()).pretty(), compact(v)))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        other => other.pretty(),
    }
}

#[cfg(test)]
#[path = "codec.test.rs"]
mod tests;
