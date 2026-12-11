use super::*;
use surface_ports::MessageDisplay;

fn decode(payload: &str) -> HookEvent {
    Codec.decode("session_start", payload).unwrap()
}

/// A claude hook payload is read into the neutral event: unified event name, native session, transcript, skill (only for the Skill tool), tool, prompt and source.
#[test]
fn test_a_payload_is_read_into_the_neutral_event() {
    let ev = decode(
        r#"{"session_id":"s1","hook_event_name":"PostToolUse","transcript_path":"/t.jsonl","tool_name":"Skill","tool_input":{"skill":"admit","args":""},"prompt":"p","source":"startup"}"#,
    );
    assert_eq!(ev.event, "post_tool");
    assert_eq!(ev.native_session, "s1");
    assert_eq!(ev.transcript, "/t.jsonl");
    assert_eq!(ev.skill, "admit");
    assert_eq!(ev.tool, "Skill");
    assert_eq!(ev.prompt, "p");
    assert_eq!(ev.source, "startup");
}

/// A payload that names no event takes the event the hook was registered for.
#[test]
fn test_the_registered_event_is_used_when_the_payload_names_none() {
    assert_eq!(decode("{}").event, "session_start");
}

/// Claude's native event names in a payload map to the unified names, and an unlisted one passes through unchanged.
#[test]
fn test_every_native_event_has_its_unified_name() {
    for (native, unified) in [
        ("PreToolUse", "pre_tool"),
        ("SessionEnd", "session_end"),
        ("Stop", "turn_end"),
        ("UserPromptSubmit", "turn_start"),
        ("PermissionRequest", "permission_ask"),
        ("Unlisted", "Unlisted"),
    ] {
        let payload = format!(r#"{{"hook_event_name":"{native}"}}"#);
        assert_eq!(decode(&payload).event, unified);
    }
}

/// Only a `Skill` tool call names a skill, not other tools that happen to have a `skill` input, and a Skill call with no input names none.
#[test]
fn test_only_the_skill_tool_runs_a_skill() {
    let other = decode(r#"{"tool_name":"Bash","tool_input":{"skill":"admit"}}"#);
    assert_eq!(other.skill, "");
    let empty = decode(r#"{"tool_name":"Skill","tool_input":{}}"#);
    assert_eq!(empty.skill, "");
}

/// The edited path is the tool's `file_path` or else its `notebook_path`, and empty for tools with neither.
#[test]
fn test_the_edited_file_is_the_file_path_or_the_notebook_path() {
    assert_eq!(
        decode(r#"{"tool_input":{"file_path":"a.md"}}"#).path,
        "a.md"
    );
    assert_eq!(
        decode(r#"{"tool_input":{"notebook_path":"n.ipynb"}}"#).path,
        "n.ipynb"
    );
    assert_eq!(decode(r#"{"tool_input":{"command":"ls"}}"#).path, "");
}

/// A payload that is not JSON is refused as a payload error.
#[test]
fn test_a_payload_that_is_no_json_is_refused() {
    assert!(matches!(
        Codec.decode("session_start", "nope"),
        Err(SurfaceError::Payload { .. })
    ));
}

/// Context rides `hookSpecificOutput` named for the native event of the unified one, so claude injects it at the right hook.
#[test]
fn test_context_rides_hook_specific_output_named_for_the_native_event() {
    let r = HookResponse {
        context: "hello".into(),
        ..HookResponse::default()
    };
    assert_eq!(
        Codec.encode("session_start", &r).unwrap(),
        "{\"hookSpecificOutput\":{\"hookEventName\":\"SessionStart\",\"additionalContext\":\"hello\"}}\n"
    );
    assert!(Codec
        .encode("post_tool", &r)
        .unwrap()
        .contains("PostToolUse"));
    assert!(Codec
        .encode("turn_start", &r)
        .unwrap()
        .contains("UserPromptSubmit"));
}

/// A notice is sent as `systemMessage`, and an empty answer is `{}`.
#[test]
fn test_a_notice_rides_system_message_and_nothing_is_an_empty_object() {
    let r = HookResponse {
        notice: "n".into(),
        ..HookResponse::default()
    };
    assert_eq!(
        Codec.encode("session_start", &r).unwrap(),
        "{\"systemMessage\":\"n\"}\n"
    );
    assert_eq!(
        Codec
            .encode("session_start", &HookResponse::default())
            .unwrap(),
        "{}\n"
    );
}

/// Context on an event claude cannot inject it at (such as `pre_tool`) is refused as unsupported.
#[test]
fn test_context_on_an_event_that_cannot_carry_it_is_refused() {
    let r = HookResponse {
        context: "c".into(),
        ..HookResponse::default()
    };
    assert!(matches!(
        Codec.encode("pre_tool", &r),
        Err(SurfaceError::Unsupported { .. })
    ));
}

/// A block is written as a `block` decision with its reason only on events where claude honours it, and refused on others.
#[test]
fn test_a_block_is_a_decision_only_where_claude_lets_it() {
    let r = HookResponse {
        block: true,
        reason: "no".into(),
        ..HookResponse::default()
    };
    assert_eq!(
        Codec.encode("turn_start", &r).unwrap(),
        "{\"decision\":\"block\",\"reason\":\"no\"}\n"
    );
    assert!(Codec.encode("session_start", &r).is_err());
}

/// The skills a transcript invoked are the `Skill` tool calls of the main thread, once each, skipping sidechains, other tools, non-assistant lines and unparsable lines.
#[test]
fn test_the_skills_a_transcript_invoked_are_its_main_threads() {
    let main = r#"{"type":"assistant","isSidechain":false,"message":{"content":[{"type":"text","text":"x"},{"type":"tool_use","name":"Skill","input":{"skill":"one"}},{"type":"tool_use","name":"Bash","input":{"skill":"no"}}]}}"#;
    let side = r#"{"type":"assistant","isSidechain":true,"message":{"content":[{"type":"tool_use","name":"Skill","input":{"skill":"two"}}]}}"#;
    let again = r#"{"type":"assistant","message":{"content":[{"type":"tool_use","name":"Skill","input":{"skill":"one"}}]}}"#;
    let user = r#"{"type":"user","message":{"content":[{"type":"tool_use","name":"Skill","input":{"skill":"three"}}]}}"#;
    let transcript = format!("{main}\nnot json\n{side}\n{again}\n{user}\n");
    assert_eq!(Codec.invoked_skills(&transcript), vec!["one".to_string()]);
}

// ---------------------------------------------------------------------------
// Real payloads from a live claude 2.1.319 run, in
// `fixtures/` (paths stripped): what the primary agent's hooks carry, which the
// codec must decode into the neutral event (plan sultry-coauthor, Q10).

const STOP: &str = include_str!("fixtures/stop.json");
const MESSAGE_DISPLAY: &str = include_str!("fixtures/message_display.json");
const POST_TOOL_BATCH: &str = include_str!("fixtures/post_tool_batch.json");
const USER_PROMPT_SUBMIT: &str = include_str!("fixtures/user_prompt_submit.json");
const SESSION_START: &str = include_str!("fixtures/session_start.json");
const SESSION_END: &str = include_str!("fixtures/session_end.json");

const SESSION: &str = "9d764b45-a56a-48d7-ac9d-c2a16c5669f1";
const PROMPT: &str = "6f73c98d-c5b4-4d59-b470-6bfaa2590443";

/// A live `Stop` payload decodes as a turn end carrying the final assistant message and the prompt id of the turn it ends.
#[test]
fn test_a_stop_carries_the_final_answer_and_the_turn_it_ends() {
    let ev = decode(STOP);
    assert_eq!(ev.event, "turn_end");
    assert_eq!(ev.native_session, SESSION);
    assert_eq!(ev.prompt_id, PROMPT);
    assert_eq!(
        ev.last_assistant_message,
        "The command `echo hi` ran and printed `hi`."
    );
}

/// A live `UserPromptSubmit` payload decodes as a turn start with the prompt text and its prompt id.
#[test]
fn test_a_user_prompt_starts_the_turn_it_names() {
    let ev = decode(USER_PROMPT_SUBMIT);
    assert_eq!(ev.event, "turn_start");
    assert_eq!(ev.prompt, "Run the shell command: echo hi");
    assert_eq!(ev.prompt_id, PROMPT);
}

/// A live `MessageDisplay` payload decodes as a piece of the assistant's text with its turn, message, index, final flag and delta.
#[test]
fn test_a_message_display_is_a_piece_of_the_assistants_text() {
    let ev = decode(MESSAGE_DISPLAY);
    assert_eq!(ev.event, "message_display");
    assert_eq!(ev.prompt_id, PROMPT);
    assert_eq!(
        ev.message,
        Some(MessageDisplay {
            turn_id: "55fb29f8-a419-4eeb-b58c-a00f05529c4e".into(),
            message_id: "546d2185-586c-49b2-b43d-d7b9cd4caa8b".into(),
            index: 0,
            is_final: true,
            delta: "The command `echo hi` ran and printed `hi`.".into(),
            ..Default::default()
        })
    );
}

/// A live `PostToolBatch` payload decodes to its tool calls in order, with tool, id, response and the input as whole compact JSON.
#[test]
fn test_a_post_tool_batch_lists_its_tool_calls_in_order() {
    let ev = decode(POST_TOOL_BATCH);
    assert_eq!(ev.event, "post_tool_batch");
    assert_eq!(ev.prompt_id, PROMPT);
    assert_eq!(ev.tool_calls.len(), 1);
    let call = &ev.tool_calls[0];
    assert_eq!(call.tool, "Bash");
    assert_eq!(call.tool_use_id, "toolu_014cEcZFXQnJtuEC6ZURCHLD");
    assert_eq!(call.response, "hi");
    // The input is carried as compact JSON, whole.
    let input = Json::parse(&call.input).unwrap();
    assert_eq!(input.get("command").and_then(Json::as_str), Some("echo hi"));
}

/// A live `SessionEnd` payload decodes as a session end carrying its reason and native session.
#[test]
fn test_a_session_end_says_why_it_ended() {
    let ev = decode(SESSION_END);
    assert_eq!(ev.event, "session_end");
    assert_eq!(ev.reason, "prompt_input_exit");
    assert_eq!(ev.native_session, SESSION);
}

/// A live `SessionStart` payload still decodes its source and session, and none of the newer turn, message or tool-call fields appear on it.
#[test]
fn test_a_session_start_still_carries_its_source_and_session() {
    let ev = decode(SESSION_START);
    assert_eq!(ev.event, "session_start");
    assert_eq!(ev.native_session, SESSION);
    assert_eq!(ev.source, "startup");
    assert_eq!(ev.last_assistant_message, "");
    assert_eq!(ev.message, None);
    assert!(ev.tool_calls.is_empty());
}

/// The bare native hook name given on the command line maps to its unified event, with an unlisted name passed through.
#[test]
fn test_a_native_hook_name_maps_to_its_unified_event() {
    for (native, unified) in [
        ("SessionStart", "session_start"),
        ("SessionEnd", "session_end"),
        ("UserPromptSubmit", "turn_start"),
        ("Stop", "turn_end"),
        ("PreToolUse", "pre_tool"),
        ("PostToolUse", "post_tool"),
        ("PostToolBatch", "post_tool_batch"),
        ("MessageDisplay", "message_display"),
        ("PermissionRequest", "permission_ask"),
        ("Unlisted", "Unlisted"),
    ] {
        assert_eq!(Codec.unified_event(native), unified, "{native}");
    }
}

/// Decoding a payload and mapping the bare native name give the same unified event, so the two tables cannot drift apart.
#[test]
fn test_decode_and_the_name_mapping_agree() {
    for native in [
        "SessionStart",
        "Stop",
        "UserPromptSubmit",
        "PostToolBatch",
        "MessageDisplay",
    ] {
        let payload = format!(r#"{{"hook_event_name":"{native}"}}"#);
        assert_eq!(
            decode(&payload).event,
            Codec.unified_event(native),
            "{native}"
        );
    }
}

/// `PreCompact` and `PostCompact` payloads decode as before and after events with their trigger, and only the after event carries the summary.
#[test]
fn test_a_compaction_names_its_trigger_and_post_compact_carries_the_summary() {
    let pre = decode(
        r#"{"session_id":"s1","prompt_id":"08f6beb1","hook_event_name":"PreCompact","trigger":"manual","custom_instructions":null}"#,
    );
    assert_eq!(pre.event, "compaction_before");
    assert_eq!(pre.prompt_id, "08f6beb1");
    assert_eq!(pre.trigger, "manual");
    assert_eq!(pre.compact_summary, "");
    let post = decode(
        r#"{"session_id":"s1","prompt_id":"08f6beb1","hook_event_name":"PostCompact","trigger":"auto","compact_summary":"The user asked."}"#,
    );
    assert_eq!(post.event, "compaction_after");
    assert_eq!(post.trigger, "auto");
    assert_eq!(post.compact_summary, "The user asked.");
}

fn batch_of(tool: &str, input: &str) -> HookEvent {
    let payload = format!(
        r#"{{"session_id":"s","prompt_id":"p","hook_event_name":"PostToolBatch","tool_calls":[{{"tool_name":"{tool}","tool_input":{input},"tool_use_id":"toolu_1","tool_response":"ok"}}]}}"#
    );
    decode(&payload)
}

/// A file tool call records only the path it touched as `claude-code.path`, never file contents or old and new strings, and no summary.
#[test]
fn test_a_file_tools_path_is_the_calls_engine_data() {
    for (tool, input) in [
        ("Read", r#"{"file_path":"/work/a.rs"}"#),
        (
            "Write",
            r#"{"file_path":"/work/a.rs","content":"SECRET-CONTENT"}"#,
        ),
        (
            "Edit",
            r#"{"file_path":"/work/a.rs","old_string":"SECRET-OLD","new_string":"y"}"#,
        ),
        ("MultiEdit", r#"{"file_path":"/work/a.rs","edits":[]}"#),
        (
            "NotebookEdit",
            r#"{"notebook_path":"/work/a.rs","new_source":"SECRET"}"#,
        ),
    ] {
        let call = &batch_of(tool, input).tool_calls[0];
        assert_eq!(call.extra["claude-code.path"], "/work/a.rs", "{tool}");
        assert!(!call.extra.contains_key("claude-code.summary"), "{tool}");
        assert!(!format!("{:?}", call.extra).contains("SECRET"), "{tool}");
    }
}

/// A non-file tool, or a file tool whose input names no path, records no `claude-code.path`.
#[test]
fn test_a_tool_that_is_no_file_tool_says_no_path() {
    for (tool, input) in [
        ("Bash", r#"{"command":"cat /etc/passwd"}"#),
        ("Glob", r#"{"pattern":"*.rs","path":"/work"}"#),
        ("Read", r#"{}"#),
    ] {
        assert!(
            !batch_of(tool, input).tool_calls[0]
                .extra
                .contains_key("claude-code.path"),
            "{tool}"
        );
    }
}

/// A batch of one `tool` call with `input` and the response document
/// `response` (JSON text), as claude writes them.
fn batch_with(tool: &str, input: &str, response: &str) -> HookEvent {
    let payload = format!(
        r#"{{"session_id":"s","prompt_id":"p","hook_event_name":"PostToolBatch","tool_calls":[{{"tool_name":"{tool}","tool_input":{input},"tool_use_id":"toolu_1","tool_response":{response}}}]}}"#
    );
    decode(&payload)
}

/// A made-up, random-looking token (not a credential).
const TOKEN: &str = "k3Jf9Zq2LmX8vB1nRt7YwP5dHs0AcE4uGiOb6QxTzVyN2Mw"; // gitleaks:allow

fn extra_of(tool: &str, input: &str, response: &str) -> std::collections::BTreeMap<String, String> {
    batch_with(tool, input, response).tool_calls[0]
        .extra
        .clone()
}

/// Each known tool summarises its input as one meaningful field (first command line, pattern and path, URL, query or description).
#[test]
fn test_each_tools_summary_is_its_one_meaningful_field() {
    for (tool, input, summary) in [
        (
            "Bash",
            r#"{"command":"cargo build --release\necho second","description":"build"}"#,
            "cargo build --release",
        ),
        (
            "Grep",
            r#"{"pattern":"TODO","path":"src/"}"#,
            "\"TODO\" in src/",
        ),
        ("Grep", r#"{"pattern":"TODO"}"#, "\"TODO\""),
        (
            "Glob",
            r#"{"pattern":"**/*.rs","path":"crates"}"#,
            "**/*.rs in crates",
        ),
        (
            "WebFetch",
            r#"{"url":"https://x.test/a","prompt":"p"}"#,
            "https://x.test/a",
        ),
        ("WebSearch", r#"{"query":"rust serde"}"#, "rust serde"),
        (
            "Task",
            r#"{"description":"Find the bug","prompt":"long"}"#,
            "Find the bug",
        ),
        (
            "Agent",
            r#"{"description":"Review it","prompt":"long"}"#,
            "Review it",
        ),
    ] {
        let extra = extra_of(tool, input, r#""ok""#);
        assert_eq!(
            extra.get("claude-code.summary").map(String::as_str),
            Some(summary),
            "{tool}: {extra:?}"
        );
    }
}

/// A tool with no meaningful field, or a file tool whose input holds content, gives no summary and leaks none of that content.
#[test]
fn test_a_tool_with_nothing_meaningful_says_no_summary() {
    for (tool, input) in [
        ("Skill", r#"{"skill":"admit"}"#),
        ("TodoWrite", r#"{"todos":[]}"#),
        ("Bash", r#"{}"#),
        ("Grep", r#"{"path":"src/"}"#),
        // A file tool keeps its path alone.
        (
            "Write",
            r#"{"file_path":"/work/a.rs","content":"SECRET-CONTENT"}"#,
        ),
    ] {
        let extra = extra_of(tool, input, r#""""#);
        assert!(
            !extra.contains_key("claude-code.summary"),
            "{tool}: {extra:?}"
        );
        assert!(!format!("{extra:?}").contains("SECRET"), "{tool}");
    }
}

/// A file tool call keeps its path, gains the first lines of its result and has no summary.
#[test]
fn test_a_file_tool_keeps_its_path_and_gains_its_result() {
    let extra = extra_of("Read", r#"{"file_path":"/work/a.rs"}"#, r#""fn main() {}""#);
    assert_eq!(extra["claude-code.path"], "/work/a.rs");
    assert_eq!(extra["claude-code.result"], "fn main() {}");
    assert!(!extra.contains_key("claude-code.summary"));
}

/// A tool result keeps only its first five lines, and each line is cut at 120 characters with an ellipsis.
#[test]
fn test_a_result_is_its_first_five_lines_each_cut_at_120() {
    let long = "x".repeat(200);
    let text = format!("1\\n2\\n3\\n4\\n5\\n6\\n{long}");
    let extra = extra_of("Bash", r#"{"command":"ls"}"#, &format!("\"{text}\""));
    assert_eq!(extra["claude-code.result"], "1\n2\n3\n4\n5");
    let extra = extra_of("Bash", r#"{"command":"ls"}"#, &format!("\"{long}\""));
    let line = &extra["claude-code.result"];
    assert_eq!(line.chars().count(), 121, "{line}");
    assert!(line.ends_with('\u{2026}'));
}

/// A Bash response document yields its stdout (or stderr when stdout is empty) as the result and a non-zero exit code as the exit, none when absent.
#[test]
fn test_a_bash_response_document_says_its_output_and_its_exit_code() {
    let extra = extra_of(
        "Bash",
        r#"{"command":"make"}"#,
        r#"{"stdout":"built\nok","stderr":"","interrupted":false,"exitCode":2}"#,
    );
    assert_eq!(extra["claude-code.result"], "built\nok");
    assert_eq!(extra["claude-code.exit"], "2");
    let failed = extra_of(
        "Bash",
        r#"{"command":"make"}"#,
        r#"{"stdout":"","stderr":"no rule","interrupted":false}"#,
    );
    assert_eq!(failed["claude-code.result"], "no rule");
    assert!(!failed.contains_key("claude-code.exit"), "{failed:?}");
}

/// A summary and result are shown as the tool gave them, so a token inside is not altered or masked by the codec.
#[test]
fn test_a_tool_summary_and_result_show_a_token_unchanged() {
    let extra = extra_of(
        "Bash",
        &format!(r#"{{"command":"curl -H token={TOKEN} https://x.test"}}"#),
        &format!(r#""KEY={TOKEN}""#),
    );
    assert_eq!(
        extra["claude-code.summary"],
        format!("curl -H token={TOKEN} https://x.test")
    );
    assert_eq!(extra["claude-code.result"], format!("KEY={TOKEN}"));
}

/// A `PreToolUse` payload decodes as the start of a call with its tool, call id, prompt id and a summary of its input.
#[test]
fn test_a_pre_tool_use_names_the_call_and_its_summary() {
    let ev = decode(
        r#"{"hook_event_name":"PreToolUse","session_id":"n1","prompt_id":"p1","tool_name":"Bash","tool_use_id":"toolu_9","tool_input":{"command":"cargo build\nsecond line"}}"#,
    );
    assert_eq!(ev.event, "pre_tool");
    assert_eq!(ev.tool, "Bash");
    assert_eq!(ev.tool_use_id, "toolu_9");
    assert_eq!(ev.prompt_id, "p1");
    assert_eq!(ev.agent_id, "");
    assert_eq!(
        ev.extra.get("claude-code.summary").map(String::as_str),
        Some("cargo build")
    );
}

/// A `PreToolUse` that happens inside a sub-agent names that agent.
#[test]
fn test_a_pre_tool_use_inside_a_sub_agent_names_it() {
    let ev = decode(
        r#"{"hook_event_name":"PreToolUse","tool_name":"Read","tool_use_id":"t","agent_id":"a1","tool_input":{"file_path":"x"}}"#,
    );
    assert_eq!(ev.agent_id, "a1");
}

/// A `PostToolUseFailure` payload decodes as a failed tool call with its error, interrupt flag and duration as details and the input summary and error text as engine data.
#[test]
fn test_tool_failed_decodes_the_failure_and_its_summary() {
    let ev = decode(
        r#"{"hook_event_name":"PostToolUseFailure","prompt_id":"p1","tool_name":"Bash","tool_use_id":"toolu_1","tool_input":{"command":"cargo build"},"error":"exit 2\nboom","is_interrupt":false,"duration_ms":1500}"#,
    );
    assert_eq!(ev.event, "post_tool_failure");
    assert_eq!(
        (ev.tool.as_str(), ev.tool_use_id.as_str()),
        ("Bash", "toolu_1")
    );
    let detail = |k: &str| ev.details.get(k).map(String::as_str);
    assert_eq!(detail("error"), Some("exit 2\nboom"));
    assert_eq!(detail("is_interrupt"), Some("false"));
    assert_eq!(detail("duration_ms"), Some("1500"));
    let extra = |k: &str| ev.extra.get(k).map(String::as_str);
    assert_eq!(extra("claude-code.summary"), Some("cargo build"));
    assert_eq!(extra("claude-code.result"), Some("exit 2\nboom"));
}

/// A `StopFailure` payload decodes as a turn failure with its error and details, and is not mistaken for a turn end.
#[test]
fn test_turn_failed_decodes_its_payload() {
    let ev = decode(
        r#"{"hook_event_name":"StopFailure","prompt_id":"p1","error":"rate_limit","error_details":"429 too many\nretry later"}"#,
    );
    assert_eq!(ev.event, "turn_failure");
    assert_eq!(ev.prompt_id, "p1");
    let detail = |k: &str| ev.details.get(k).map(String::as_str);
    assert_eq!(detail("error"), Some("rate_limit"));
    assert_eq!(detail("error_details"), Some("429 too many\nretry later"));
    assert_eq!(
        ev.extra.get("claude-code.result").map(String::as_str),
        Some("429 too many\nretry later")
    );
    // A failed turn is no Stop: it is its own event.
    assert_ne!(ev.event, "turn_end");
}

/// A `SubagentStart` payload decodes as a sub-agent start carrying its agent id and type.
#[test]
fn test_subagent_started_decodes_its_payload() {
    let ev = decode(
        r#"{"hook_event_name":"SubagentStart","prompt_id":"p1","agent_id":"a1","agent_type":"Explore"}"#,
    );
    assert_eq!(ev.event, "subagent_start");
    assert_eq!(ev.agent_id, "a1");
    assert_eq!(
        ev.details.get("agent_type").map(String::as_str),
        Some("Explore")
    );
}

/// A `SubagentStop` payload decodes as the sub-agent's own stop with its final message, never as the session's turn end.
#[test]
fn test_subagent_stopped_decodes_its_payload() {
    let ev = decode(
        r#"{"hook_event_name":"SubagentStop","prompt_id":"p1","agent_id":"a1","agent_type":"Explore","stop_hook_active":false,"agent_transcript_path":"/t/a1.jsonl","last_assistant_message":"found it"}"#,
    );
    // Owner 2026-11-30: a sub-agent's stop is its own event, never the session's
    // turn end.
    assert_eq!(ev.event, "subagent_stop");
    assert_ne!(ev.event, "turn_end");
    assert_eq!(ev.agent_id, "a1");
    assert_eq!(ev.last_assistant_message, "found it");
}

/// A `Notification` payload decodes with its type and title as details and its message as the summary.
#[test]
fn test_notified_decodes_its_payload() {
    let ev = decode(
        r#"{"hook_event_name":"Notification","prompt_id":"p1","message":"Claude needs your permission to use Bash","title":"Permission","notification_type":"permission_prompt"}"#,
    );
    assert_eq!(ev.event, "notification");
    let detail = |k: &str| ev.details.get(k).map(String::as_str);
    assert_eq!(detail("notification_type"), Some("permission_prompt"));
    assert_eq!(detail("title"), Some("Permission"));
    assert_eq!(
        ev.extra.get("claude-code.summary").map(String::as_str),
        Some("Claude needs your permission to use Bash")
    );
}

/// A `PermissionDenied` payload decodes with its tool, call id, reason and a summary of the denied input.
#[test]
fn test_tool_denied_decodes_its_payload() {
    let ev = decode(
        r#"{"hook_event_name":"PermissionDenied","prompt_id":"p1","tool_name":"Bash","tool_use_id":"toolu_1","tool_input":{"command":"rm -rf build"},"reason":"denied by rule Bash(rm:*)"}"#,
    );
    assert_eq!(ev.event, "permission_denied");
    assert_eq!(
        (ev.tool.as_str(), ev.tool_use_id.as_str()),
        ("Bash", "toolu_1")
    );
    assert_eq!(ev.reason, "denied by rule Bash(rm:*)");
    assert_eq!(
        ev.extra.get("claude-code.summary").map(String::as_str),
        Some("rm -rf build")
    );
}

/// An `Elicitation` payload decodes with its server, id and mode as details and its message as the summary, dropping the requested schema.
#[test]
fn test_elicitation_asked_decodes_its_payload() {
    let ev = decode(
        r#"{"hook_event_name":"Elicitation","prompt_id":"p1","mcp_server_name":"github","message":"Pick a repository","mode":"form","elicitation_id":"e1","requested_schema":{"type":"object"}}"#,
    );
    assert_eq!(ev.event, "elicitation");
    let detail = |k: &str| ev.details.get(k).map(String::as_str);
    assert_eq!(detail("mcp_server_name"), Some("github"));
    assert_eq!(detail("elicitation_id"), Some("e1"));
    assert_eq!(detail("mode"), Some("form"));
    assert_eq!(detail("requested_schema"), None);
    assert_eq!(
        ev.extra.get("claude-code.summary").map(String::as_str),
        Some("Pick a repository")
    );
}

/// An `ElicitationResult` payload decodes with the action taken and the answer content as compact JSON.
#[test]
fn test_elicitation_answered_decodes_its_payload() {
    let ev = decode(
        r#"{"hook_event_name":"ElicitationResult","mcp_server_name":"github","elicitation_id":"e1","action":"accept","content":{"repo":"x/y"}}"#,
    );
    assert_eq!(ev.event, "elicitation_result");
    let detail = |k: &str| ev.details.get(k).map(String::as_str);
    assert_eq!(detail("action"), Some("accept"));
    assert_eq!(detail("content"), Some(r#"{"repo":"x/y"}"#));
}

/// A `UserPromptExpansion` payload decodes with the expanded prompt and the command name, args and expansion type as details.
#[test]
fn test_prompt_expanded_decodes_its_payload() {
    let ev = decode(
        r#"{"hook_event_name":"UserPromptExpansion","prompt_id":"p1","expansion_type":"slash_command","command_name":"review","command_args":"main..HEAD","command_source":"project","prompt":"Review the diff..."}"#,
    );
    assert_eq!(ev.event, "prompt_expansion");
    assert_eq!(ev.prompt, "Review the diff...");
    let detail = |k: &str| ev.details.get(k).map(String::as_str);
    assert_eq!(detail("command_name"), Some("review"));
    assert_eq!(detail("command_args"), Some("main..HEAD"));
    assert_eq!(detail("expansion_type"), Some("slash_command"));
}

/// An `InstructionsLoaded` payload decodes with its file, memory type and glob list joined by lines as details.
#[test]
fn test_instructions_loaded_decodes_its_payload() {
    let ev = decode(
        r#"{"hook_event_name":"InstructionsLoaded","file_path":"/p/CLAUDE.md","memory_type":"Project","load_reason":"session_start","globs":["src/**","docs/**"]}"#,
    );
    assert_eq!(ev.event, "instructions_loaded");
    let detail = |k: &str| ev.details.get(k).map(String::as_str);
    assert_eq!(detail("file_path"), Some("/p/CLAUDE.md"));
    assert_eq!(detail("memory_type"), Some("Project"));
    assert_eq!(detail("globs"), Some("src/**\ndocs/**"));
}

/// A list detail that is not all strings is kept as one compact JSON document instead of joined lines.
#[test]
fn test_a_mixed_list_detail_is_kept_as_compact_json() {
    let ev = decode(
        r#"{"hook_event_name":"InstructionsLoaded","file_path":"/p/CLAUDE.md","globs":["src/**",7]}"#,
    );
    let detail = |k: &str| ev.details.get(k).map(String::as_str);
    assert_eq!(detail("globs"), Some(r#"["src/**",7]"#));
}

/// A `TaskCreated` payload decodes with its task id and subject as details and leaves out the long description.
#[test]
fn test_task_created_decodes_its_payload() {
    let ev = decode(
        r#"{"hook_event_name":"TaskCreated","prompt_id":"p1","task_id":"t1","task_subject":"Write the tests","task_description":"long text","teammate_name":"bob"}"#,
    );
    assert_eq!(ev.event, "task_created");
    let detail = |k: &str| ev.details.get(k).map(String::as_str);
    assert_eq!(detail("task_id"), Some("t1"));
    assert_eq!(detail("task_subject"), Some("Write the tests"));
    assert_eq!(detail("task_description"), None);
}

/// A `TaskCompleted` payload decodes with its task id and subject as details and leaves out the long description.
#[test]
fn test_task_completed_decodes_its_payload() {
    let ev = decode(
        r#"{"hook_event_name":"TaskCompleted","prompt_id":"p1","task_id":"t1","task_subject":"Write the tests","task_description":"long text","teammate_name":"bob"}"#,
    );
    assert_eq!(ev.event, "task_completed");
    let detail = |k: &str| ev.details.get(k).map(String::as_str);
    assert_eq!(detail("task_id"), Some("t1"));
    assert_eq!(detail("task_subject"), Some("Write the tests"));
    assert_eq!(detail("task_description"), None);
}
