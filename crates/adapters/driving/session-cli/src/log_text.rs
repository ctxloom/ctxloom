//! A log entry in plain words (the screen's log pane, and its text seam): who
//! said what, or what the daemon did. Display only: the entry is the data,
//! and nothing of its JSON, its engine data or its session shows here.

use crate::screen::Tone;
use daemon_proto::v1::{
    self, log_ask, log_compaction, log_elicitation, log_entry::Entry as Arm, log_lifecycle,
    log_subagent, log_task, log_tool,
};

/// What a log is the log of, as an entry's text needs it: the session's
/// project root (a path under it is said relative to it) and its engine (the
/// key its engine data is kept under, `<engine>.path`).
#[derive(Clone, Copy, Default)]
pub(crate) struct Of<'a> {
    pub project_root: &'a str,
    pub engine: &'a str,
}

/// What `entry` says, as plain text: one line, and a tool's result's lines
/// after it (each on a line of its own).
pub(crate) fn text_of(entry: &v1::LogEntry, of: &Of<'_>) -> String {
    match &entry.entry {
        Some(Arm::Prompt(prompt)) => format!("user: {}", prompt.text),
        Some(Arm::Words(words)) => format!("assistant: {}", words.text),
        Some(Arm::Tool(tool)) => tool_text(tool, &entry.extra, of),
        Some(Arm::ToolStarted(started)) => {
            let said = format!("tool {} started", started.name);
            match entry.extra.get(&format!("{}.summary", of.engine)) {
                Some(summary) => format!("{said}: {summary}"),
                None => said,
            }
        }
        Some(Arm::TurnEnd(_)) => "turn ended".to_string(),
        Some(Arm::Compaction(compaction)) => {
            let phase = match log_compaction::Phase::try_from(compaction.phase) {
                Ok(log_compaction::Phase::After) => "after",
                _ => "before",
            };
            format!("compacted ({phase}, {})", compaction.trigger)
        }
        Some(Arm::Clear(_)) => "conversation cleared".to_string(),
        Some(Arm::Gap(gap)) => format!("gap: {} not recorded ({})", gap.dropped, gap.why),
        Some(Arm::Lifecycle(lifecycle)) => lifecycle_text(lifecycle),
        Some(Arm::Ask(ask)) => ask_text(ask),
        Some(arm) => recorded_text(arm, entry, of),
        None => "(an entry this ctxloom cannot read)".to_string(),
    }
}

/// What an entry of the capture kinds beyond the transcript's own says.
fn recorded_text(arm: &Arm, entry: &v1::LogEntry, of: &Of<'_>) -> String {
    match arm {
        Arm::ToolFailed(failed) => {
            let what = if failed.is_interrupt {
                "interrupted"
            } else {
                "failed"
            };
            let data = |name: &str| entry.extra.get(&format!("{}.{name}", of.engine));
            let first = match data("summary") {
                Some(summary) => format!("tool {} {what}: {summary}", failed.name),
                None => format!("tool {} {what}", failed.name),
            };
            data("result")
                .map(|result| {
                    result
                        .lines()
                        .fold(first.clone(), |said, line| format!("{said}\n  {line}"))
                })
                .unwrap_or(first)
        }
        Arm::TurnFailed(failed) => {
            let first = format!("turn failed: {}", failed.error);
            entry
                .extra
                .get(&format!("{}.result", of.engine))
                .map(|result| {
                    result
                        .lines()
                        .fold(first.clone(), |said, line| format!("{said}\n  {line}"))
                })
                .unwrap_or(first)
        }
        Arm::Subagent(sub) => {
            let kind = match log_subagent::State::try_from(sub.state) {
                Ok(log_subagent::State::Stopped) => "finished",
                _ => "started",
            };
            match sub.agent_type.as_str() {
                "" => format!("subagent {kind}"),
                agent => format!("subagent {agent} {kind}"),
            }
        }
        Arm::Notified(note) => {
            let said = entry
                .extra
                .get(&format!("{}.summary", of.engine))
                .map_or(note.title.as_str(), String::as_str);
            match said {
                "" => format!("notification ({})", note.notification_type),
                said => format!("notification ({}): {said}", note.notification_type),
            }
        }
        Arm::ToolDenied(denied) => {
            let first = match denied.reason.as_str() {
                "" => format!("tool {} denied", denied.name),
                reason => format!("tool {} denied: {reason}", denied.name),
            };
            match entry.extra.get(&format!("{}.summary", of.engine)) {
                Some(summary) => format!("{first}\n  {summary}"),
                None => first,
            }
        }
        Arm::EngineSessionEnd(ended) => match ended.reason.as_str() {
            "" => "engine session ended".to_string(),
            reason => format!("engine session ended ({reason})"),
        },
        _ => interaction_text(arm, entry, of),
    }
}

/// What an entry of the interaction kinds (an elicitation, an expansion, the
/// instructions loaded, a task) says.
fn interaction_text(arm: &Arm, entry: &v1::LogEntry, of: &Of<'_>) -> String {
    match arm {
        Arm::Elicitation(asked) => {
            let answered = log_elicitation::State::try_from(asked.state)
                == Ok(log_elicitation::State::Answered);
            if answered {
                format!("elicitation by {}: {}", asked.mcp_server, asked.action)
            } else {
                let first = format!("elicitation by {} asked", asked.mcp_server);
                match entry.extra.get(&format!("{}.summary", of.engine)) {
                    Some(summary) => format!("{first}: {summary}"),
                    None => first,
                }
            }
        }
        Arm::PromptExpanded(expanded) => {
            let name = match (
                expanded.expansion_type.as_str(),
                expanded.command_name.as_str(),
            ) {
                ("slash_command", name) if !name.starts_with('/') => format!("/{name}"),
                (_, name) => name.to_string(),
            };
            format!(
                "expanded {name} ({}), {}",
                expanded.expansion_type,
                size_text(expanded.expansion_bytes)
            )
        }
        Arm::InstructionsLoaded(loaded) => format!(
            "instructions loaded: {} ({}, {})",
            shown_path(&loaded.file_path, of.project_root),
            loaded.memory_type,
            loaded.load_reason
        ),
        Arm::Task(task) => {
            let kind = match log_task::State::try_from(task.state) {
                Ok(log_task::State::Completed) => "completed",
                _ => "created",
            };
            match task.subject.as_str() {
                "" => format!("task {kind}"),
                subject => format!("task {kind}: {subject}"),
            }
        }
        _ => "(an entry this ctxloom cannot read)".to_string(),
    }
}

/// The tone of what `entry` says: a prompt strong, a tool call its own (a
/// failure, a fault), the record of what the daemon did quiet.
pub(crate) fn tone_of(entry: &v1::LogEntry, of: &Of<'_>) -> Option<Tone> {
    match &entry.entry {
        Some(Arm::Prompt(_)) => Some(Tone::User),
        Some(Arm::Words(_)) => Some(Tone::Assistant),
        Some(Arm::Tool(tool)) => {
            let errored =
                tool.status.map(log_tool::Status::try_from) == Some(Ok(log_tool::Status::Error));
            let exit = entry.extra.get(&format!("{}.exit", of.engine));
            let failed = exit.is_some_and(|code| code.trim().parse::<i64>().is_ok_and(|c| c != 0));
            Some(if errored || failed {
                Tone::Fault
            } else {
                Tone::Tool
            })
        }
        Some(Arm::ToolStarted(_)) => Some(Tone::Tool),
        Some(Arm::Gap(_)) => Some(Tone::Fault),
        Some(Arm::Lifecycle(lifecycle)) => Some(
            if lifecycle.kind == log_lifecycle::Kind::LaunchFailed as i32 {
                Tone::Fault
            } else {
                Tone::Quiet
            },
        ),
        Some(Arm::TurnEnd(_) | Arm::Compaction(_) | Arm::Clear(_)) => Some(Tone::Quiet),
        Some(arm) => recorded_tone(arm),
        None => None,
    }
}

/// The tone of an entry of the capture kinds beyond the transcript's own.
fn recorded_tone(arm: &Arm) -> Option<Tone> {
    match arm {
        Arm::ToolFailed(_) => Some(Tone::Fault),
        Arm::TurnFailed(_) => Some(Tone::Fault),
        Arm::Subagent(_) => Some(Tone::Tool),
        Arm::Notified(_) => Some(Tone::Strong),
        Arm::ToolDenied(_) => Some(Tone::Fault),
        Arm::EngineSessionEnd(_) => Some(Tone::Quiet),
        Arm::Elicitation(_) => Some(Tone::Tool),
        Arm::PromptExpanded(_) => Some(Tone::Quiet),
        Arm::InstructionsLoaded(_) => Some(Tone::Quiet),
        Arm::Task(_) => Some(Tone::Quiet),
        _ => None,
    }
}

fn tool_text(
    tool: &v1::LogTool,
    extra: &std::collections::BTreeMap<String, String>,
    of: &Of<'_>,
) -> String {
    // What the call's engine adapter attached (`<engine>.<name>`); no other
    // key is read.
    let data = |name: &str| extra.get(&format!("{}.{name}", of.engine));
    let how = match tool.status.map(log_tool::Status::try_from) {
        Some(Ok(log_tool::Status::Error)) => ", error",
        _ => "",
    };
    let first = match data("summary") {
        // The call, in the words of its input's one meaningful field.
        Some(summary) => {
            let exit = data("exit")
                .map(|code| format!(" (exit {code})"))
                .unwrap_or_default();
            format!("tool {}: {summary}{exit}{how}", tool.name)
        }
        None => {
            let path = data("path")
                .map(|path| format!(", {}", shown_path(path, of.project_root)))
                .unwrap_or_default();
            format!(
                "tool {}{path}, input {}, result {}{how}",
                tool.name,
                size_text(tool.input_bytes),
                size_text(tool.response_bytes),
            )
        }
    };
    // The input's text, where the call recorded it: the history kept, each
    // line indented under the call.
    let first = if tool.input.is_empty() {
        first
    } else {
        tool.input
            .lines()
            .fold(format!("{first}\n  input:"), |said, line| {
                format!("{said}\n    {line}")
            })
    };
    // The first lines of its result, each a line of the log of its own.
    data("result")
        .map(|result| {
            result
                .lines()
                .fold(first.clone(), |said, line| format!("{said}\n  {line}"))
        })
        .unwrap_or(first)
}

/// `path` relative to the project root when it is under it, else as given.
fn shown_path<'a>(path: &'a str, root: &str) -> &'a str {
    let root = root.trim_end_matches('/');
    match path
        .strip_prefix(root)
        .and_then(|rest| rest.strip_prefix('/'))
    {
        Some(under) if !root.is_empty() && !under.is_empty() => under,
        _ => path,
    }
}

/// A size as people read it: bytes, then kilobytes, then megabytes (1024).
fn size_text(bytes: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = KB * KB;
    match bytes {
        0..KB => format!("{bytes} B"),
        KB..MB => format!("{:.1} KB", bytes as f64 / KB as f64),
        _ => format!("{:.1} MB", bytes as f64 / MB as f64),
    }
}

fn lifecycle_text(lifecycle: &v1::LogLifecycle) -> String {
    use log_lifecycle::Kind;
    let run = lifecycle.run;
    let cause = &lifecycle.cause;
    match Kind::try_from(lifecycle.kind) {
        // The entry carries its engine; the words do not say it.
        Ok(Kind::Started) => "started".to_string(),
        Ok(Kind::Rehosted) => format!("re-hosted, run {run}"),
        Ok(Kind::Restarted) => format!("restarted, run {run}"),
        Ok(Kind::Resumed) => format!("resumed, run {run}"),
        Ok(Kind::Exited) => format!("run {run} ended: {cause}"),
        Ok(Kind::RestartOwed) => format!("a restart is owed for run {run}"),
        Ok(Kind::Closed) => format!("closed: {cause}"),
        Ok(Kind::Reopened) => format!("reopened: {cause}"),
        Ok(Kind::LaunchFailed) if lifecycle.child.is_empty() => format!("launch failed: {cause}"),
        Ok(Kind::LaunchFailed) => format!("launch of {} failed: {cause}", lifecycle.child),
        _ => "(a lifecycle event this ctxloom cannot read)".to_string(),
    }
}

fn ask_text(ask: &v1::LogAsk) -> String {
    let name = &ask.ask;
    match log_ask::State::try_from(ask.state) {
        Ok(log_ask::State::Asked) => format!("{name}: asked {} {}", ask.tool, ask.input_excerpt),
        Ok(log_ask::State::Answered) => format!("{name}: answered {}", ask.option),
        Ok(log_ask::State::Expired) => format!("{name}: expired"),
        Ok(log_ask::State::Withdrawn) => format!("{name}: withdrawn"),
        _ => format!("{name}: (an ask state this ctxloom cannot read)"),
    }
}

#[cfg(test)]
#[path = "log_text.test.rs"]
mod tests;
