//! The hooks a program was given: `hooks.<Event>[{matcher, hooks:[{type:"command", command, args?}]}]` in the `--settings` file,
//! each run with the event as JSON on its stdin, as claude does: as `sh -c <command>`, or, when the hook has `args`, as the
//! program `command` with those arguments and no shell. The payloads follow the recorded ones
//! (`engine-claude/src/fixtures/*.json`).

use std::io::Write;
use std::process::{Command, Stdio};

use serde_json::{json, Value};

/// What a hook answered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HookAnswer {
    pub stdout: String,
    /// `None`: the hook was killed by a signal or could not be run.
    pub status: Option<i32>,
    /// A hook was configured for the event, and ran.
    pub ran: bool,
}

/// The payload of `event`, as the recorded ones are built: the session, the event's name, and what is the event's own.
pub fn payload(session: &str, prompt_id: &str, event: &str, own: &Value) -> Value {
    let mut payload = json!({"session_id": session, "hook_event_name": event});
    if matches!(
        event,
        "UserPromptSubmit"
            | "PreToolUse"
            | "PostToolUse"
            | "PostToolBatch"
            | "Stop"
            | "Interrupt"
            | "Notification"
    ) {
        payload["prompt_id"] = Value::from(prompt_id);
        payload["permission_mode"] = Value::from("default");
    }
    if let (Some(into), Some(from)) = (payload.as_object_mut(), own.as_object()) {
        for (key, value) in from {
            into.insert(key.clone(), value.clone());
        }
    }
    payload
}

/// Runs every hook that `settings` has for `event` (and, for a tool event, whose matcher names `tool`), and returns the answer
/// of the last. A program with no hook for the event runs nothing.
pub fn call(settings: &Value, event: &str, tool: Option<&str>, payload: &Value) -> HookAnswer {
    let mut answer = HookAnswer::default();
    let Some(groups) = settings
        .get("hooks")
        .and_then(|h| h.get(event))
        .and_then(Value::as_array)
    else {
        return answer;
    };
    for group in groups {
        let matcher = group.get("matcher").and_then(Value::as_str);
        if let (Some(matcher), Some(tool)) = (matcher, tool) {
            if !matcher.split('|').any(|m| m == tool) {
                continue;
            }
        }
        let commands = group
            .get("hooks")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|h| {
                let command = h.get("command").and_then(Value::as_str)?;
                let args: Option<Vec<&str>> = h
                    .get("args")
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(Value::as_str).collect());
                Some((command, args))
            });
        for (command, args) in commands {
            answer = run(command, args.as_deref(), payload);
        }
    }
    answer
}

fn run(command: &str, args: Option<&[&str]>, payload: &Value) -> HookAnswer {
    let mut process = match args {
        Some(args) => {
            let mut process = Command::new(command);
            process.args(args);
            process
        }
        None => {
            let mut process = Command::new("sh");
            process.arg("-c").arg(command);
            process
        }
    };
    let Ok(mut child) = process
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return HookAnswer::default();
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(payload.to_string().as_bytes());
    }
    match child.wait_with_output() {
        Ok(out) => HookAnswer {
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            status: out.status.code(),
            ran: true,
        },
        Err(_) => HookAnswer {
            ran: true,
            ..HookAnswer::default()
        },
    }
}

/// The text a hook's answer adds to the conversation, if it adds any: `additionalContext`, at the top or under
/// `hookSpecificOutput` (claude's documented place; not recorded here).
pub fn added_context(answer: &HookAnswer) -> Option<String> {
    let parsed: Value = serde_json::from_str(answer.stdout.trim()).ok()?;
    parsed
        .get("hookSpecificOutput")
        .unwrap_or(&parsed)
        .get("additionalContext")
        .and_then(Value::as_str)
        .map(str::to_string)
}

#[cfg(test)]
#[path = "hooks.test.rs"]
mod tests;
