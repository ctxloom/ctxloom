//! Hooks in claude's `settings.json`: `hooks.<NativeEvent>[{matcher, hooks:
//! [...]}]`.

use std::collections::BTreeMap;

use surface_ports::{Hook, Json, JsonOp, SurfaceError};

/// The engine whose callbacks these are: written into every ctxloom
/// callback so it decodes the payload with this engine's codec.
const ENGINE: &str = crate::NAME;

/// Claude's native event for each unified one, and the matcher an event narrowed by its name carries. The moments that authors' hooks
/// are written for are `hook_entries`' (one table, not two); what is left here is the rest of the events that ctxloom's own callbacks
/// are installed at.
fn route(unified: &str) -> Option<(&'static str, Option<&'static str>, bool)> {
    if let Some(moment) = hook_entries::Moment::parse(unified) {
        let route = hook_entries::route(ENTRIES_ENGINE, moment);
        return Some((route.event, route.matcher, route.takes_matcher));
    }
    Some(match unified {
        // Neither carries a tool matcher: the whole batch, the whole message.
        "post_tool_batch" => ("PostToolBatch", None, false),
        "message_display" => ("MessageDisplay", None, false),
        // A compaction's hooks, by the unified name or the engine's own: no
        // matcher.
        "compaction_before" | "PreCompact" => ("PreCompact", None, false),
        "compaction_after" | "PostCompact" => ("PostCompact", None, false),
        "post_tool_failure" => ("PostToolUseFailure", None, true),
        "turn_failure" => ("StopFailure", None, false),
        "subagent_start" => ("SubagentStart", None, false),
        "subagent_stop" => ("SubagentStop", None, false),
        "notification" => ("Notification", None, false),
        "interrupt" => ("Interrupt", None, false),
        "permission_denied" => ("PermissionDenied", None, true),
        "elicitation" => ("Elicitation", None, false),
        "elicitation_result" => ("ElicitationResult", None, false),
        "prompt_expansion" => ("UserPromptExpansion", None, false),
        "instructions_loaded" => ("InstructionsLoaded", None, false),
        "task_created" => ("TaskCreated", None, false),
        "task_completed" => ("TaskCompleted", None, false),
        _ => return None,
    })
}

/// The engine `hook_entries` writes this crate's entries for.
const ENTRIES_ENGINE: hook_entries::Engine = hook_entries::Engine::ClaudeCode;

/// Claude's matcher for a tool class.
fn matcher_of(class: &str) -> Option<&'static str> {
    hook_entries::tool_matcher(ENTRIES_ENGINE, class)
}

/// The hook as `settings.json` spells it; the type defaults to `command`.
fn value(hook: &Hook) -> Json {
    let mut members = hook.json_members();
    if hook.is_async {
        members.push(("async", Json::Bool(true)));
    }
    // A failure of the hook is a no, where its author or its caller said so (Claude's own default is to go on).
    if hook.on_failure == Some(hook_entries::OnFailure::Deny) {
        members.push(("onFailure", Json::text("block")));
    }
    Json::object(members)
}

/// Where the hook `hook` of the unified event `unified` is written: the native event and the matcher of its group; none for an event
/// that claude has no native form of. An author's hook at one of the moments `hook_entries` knows is placed by it; ctxloom's own
/// callbacks are not, they stand at the events of [`route`].
fn placed(
    unified: &str,
    hook: &Hook,
) -> Result<Option<(&'static str, Option<String>)>, SurfaceError> {
    let unsupported = |what: String| SurfaceError::Unsupported {
        engine: ENGINE.to_string(),
        what,
    };
    let name = if hook.command.is_empty() {
        &hook.prompt
    } else {
        &hook.command
    };
    if !hook.is_callback() && hook_entries::Moment::parse(unified).is_some() {
        let one = hook_entries::Hook {
            name: name.clone(),
            moment: unified.to_string(),
            tool: Some(hook.tool.clone()).filter(|t| !t.is_empty()),
            matcher: Some(hook.matcher.clone()).filter(|m| !m.is_empty()),
            on_failure: hook.on_failure,
        };
        let mut placed = hook_entries::place(ENTRIES_ENGINE, &[one]);
        return match (placed.entries.pop(), placed.gaps.pop()) {
            (Some(entry), _) => Ok(Some((entry.event, entry.matcher))),
            (None, Some(gap)) => Err(unsupported(gap_text(unified, name, &gap.kind))),
            (None, None) => Ok(None),
        };
    }
    let Some((event, default, _)) = route(unified) else {
        return Ok(None);
    };
    let matcher = if !hook.matcher.is_empty() {
        Some(hook.matcher.clone())
    } else if !hook.tool.is_empty() {
        let class = matcher_of(&hook.tool).ok_or_else(|| {
            unsupported(gap_text(
                unified,
                name,
                &hook_entries::GapKind::NoSuchTool {
                    tool: hook.tool.clone(),
                },
            ))
        })?;
        Some(class.to_string())
    } else {
        default.map(str::to_string)
    };
    Ok(Some((event, matcher)))
}

/// What a gap says, for the refusal of a launch that was handed what it cannot carry.
pub(crate) fn gap_text(unified: &str, name: &str, kind: &hook_entries::GapKind) -> String {
    match kind {
        hook_entries::GapKind::NoSuchTool { tool } => format!(
            "it has no {tool:?} tool, so the {unified} hook {name:?} cannot be narrowed to it"
        ),
        hook_entries::GapKind::NoSuchMoment { moment } => {
            format!("it has no {moment:?} moment, so the hook {name:?} cannot be placed")
        }
    }
}

/// Each hook as a claim on its entry in the group its matcher selects, a
/// ctxloom callback calling `program`.
pub(crate) fn ops(
    hooks: &BTreeMap<String, Vec<Hook>>,
    program: &str,
) -> Result<Vec<JsonOp>, SurfaceError> {
    let mut ops: Vec<JsonOp> = Vec::new();
    for (unified, list) in hooks {
        let takes_matcher = hook_entries::Moment::parse(unified)
            .map(|m| hook_entries::route(ENTRIES_ENGINE, m).takes_matcher)
            .or_else(|| route(unified).map(|(_, _, takes)| takes));
        for hook in list {
            let Some((event, matcher)) = placed(unified, hook)? else {
                continue;
            };
            let op = JsonOp::HookEntry {
                event: event.to_string(),
                matcher: matcher.filter(|_| takes_matcher.unwrap_or(false)),
                value: value(&hook.installed_as(ENGINE, event, program)),
            };
            // A hook routed twice is claimed once.
            if !ops.contains(&op) {
                ops.push(op);
            }
        }
    }
    Ok(ops)
}

/// The unified events the terminal session's home is installed to call
/// ctxloom for: the primary agent's data comes from them. `session_end` is
/// among them (owner 2026-11-30) as a PLAIN log record of the engine's own
/// session ending (`EngineSessionEnded`): it never ends the ctxloom session,
/// whose end is its run's (owner 2026-11-15). A child's home registers none of
/// the per-process ones (`claude -p` fires them every turn): `session_start`,
/// `session_end`, `notification` and `instructions_loaded`.
const HOME_EVENTS: &[&str] = &[
    "session_start",
    "turn_start",
    "message_display",
    "pre_tool",
    // Where ctxloom gives guidance that changed to an agent in one long turn (Claude takes `additionalContext` from it).
    "post_tool",
    "post_tool_batch",
    "turn_end",
    "PreCompact",
    "PostCompact",
    "post_tool_failure",
    "turn_failure",
    "subagent_start",
    "subagent_stop",
    "notification",
    // Esc ends a turn with no `Stop`: the run learns of the end from this one (measured, 2.1.358).
    "interrupt",
    "permission_denied",
    "session_end",
    "elicitation",
    "elicitation_result",
    "prompt_expansion",
    "instructions_loaded",
    "task_created",
    "task_completed",
];

/// The unified events a child's home is installed to call ctxloom for (owner
/// ruling 51): the per-turn ones. `SessionStart` and `SessionEnd` fire once
/// per `claude -p` PROCESS, that is every turn, so they say nothing of the
/// session and are not registered.
const CHILD_EVENTS: &[&str] = &[
    "turn_start",
    "message_display",
    "pre_tool",
    // Where ctxloom gives guidance that changed to an agent in one long turn (Claude takes `additionalContext` from it).
    "post_tool",
    "post_tool_batch",
    "turn_end",
    "PreCompact",
    "PostCompact",
    "post_tool_failure",
    "turn_failure",
    "subagent_start",
    "subagent_stop",
    "permission_denied",
    "elicitation",
    "elicitation_result",
    "prompt_expansion",
    "task_created",
    "task_completed",
];

/// The `settings.json` of a session home: every one of [`HOME_EVENTS`] (the
/// terminal session's) or [`CHILD_EVENTS`] (a child's turn) calls the binary
/// `program`'s `hook <engine> execute <Event>`.
pub(crate) fn home_settings(interactive: bool, program: &str) -> String {
    let callback = Hook {
        command: surface_ports::CALLBACK_PROGRAM.to_string(),
        args: vec!["hook".to_string()],
        ..Hook::default()
    };
    let registered = if interactive {
        HOME_EVENTS
    } else {
        CHILD_EVENTS
    };
    let hooks: BTreeMap<String, Vec<Hook>> = registered
        .iter()
        .map(|event| (event.to_string(), vec![callback.clone()]))
        .collect();
    let mut events: Vec<(String, Json)> = Vec::new();
    for op in ops(&hooks, program).unwrap_or_default() {
        if let JsonOp::HookEntry { event, value, .. } = op {
            events.push((
                event,
                Json::Array(vec![Json::object([("hooks", Json::Array(vec![value]))])]),
            ));
        }
    }
    let doc = Json::object([("hooks", Json::object(events))]);
    format!("{}\n", doc.pretty())
}

/// The native events a child's turn never registers (owner ruling 51):
/// `claude -p` fires them once per process, that is every turn.
const PER_PROCESS: &[&str] = &["SessionStart", "SessionEnd"];

/// What a launch's selection carries of hooks (owner ruling 2026-11-12: the
/// authored hooks and ctxloom's own callbacks ride the launch), as claims on
/// the hooks file: each hook its own claim; for a child's turn none of the
/// per-process events. A hook claude cannot route (narrowed to a tool class
/// it has no matcher for) is never dropped unsaid: the answer is why
/// (`run-ports-engine-cannot-carry`, nothing launched).
pub(crate) fn launch_ops(
    hooks: &BTreeMap<String, Vec<Hook>>,
    program: &str,
    interactive: bool,
) -> Result<Vec<JsonOp>, String> {
    let mut all: Vec<JsonOp> = Vec::new();
    for (event, list) in hooks {
        for hook in list {
            let one = BTreeMap::from([(event.clone(), vec![hook.clone()])]);
            let routed = ops(&one, program).map_err(|e| match e {
                SurfaceError::Unsupported { what, .. } => what,
                other => other.to_string(),
            })?;
            for op in routed {
                let per_process = matches!(&op,
                    JsonOp::HookEntry { event, .. } if PER_PROCESS.contains(&event.as_str()));
                if (interactive || !per_process) && !all.contains(&op) {
                    all.push(op);
                }
            }
        }
    }
    Ok(all)
}

/// `op` (a hook entry) laid into the settings document `doc`: the entry in
/// the group of its event whose matcher is its own (made where there is
/// none), once.
pub(crate) fn lay(doc: &mut Json, op: JsonOp) {
    let JsonOp::HookEntry {
        event,
        matcher,
        value,
    } = op
    else {
        return;
    };
    if !matches!(doc.get("hooks"), Some(Json::Object(_))) {
        doc.set("hooks", Json::Object(Vec::new()));
    }
    let Some(hooks) = doc.get_mut("hooks") else {
        return;
    };
    if !matches!(hooks.get(&event), Some(Json::Array(_))) {
        hooks.set(&event, Json::Array(Vec::new()));
    }
    let Some(Json::Array(groups)) = hooks.get_mut(&event) else {
        return;
    };
    let ours = |group: &Json| group.get("matcher").and_then(Json::as_str) == matcher.as_deref();
    if !groups.iter().any(ours) {
        let mut members = Vec::new();
        if let Some(matcher) = &matcher {
            members.push(("matcher", Json::text(matcher.as_str())));
        }
        members.push(("hooks", Json::Array(Vec::new())));
        groups.push(Json::object(members));
    }
    let Some(group) = groups.iter_mut().find(|g| ours(g)) else {
        return;
    };
    if let Some(Json::Array(entries)) = group.get_mut("hooks") {
        if !entries.contains(&value) {
            entries.push(value);
        }
    }
}

/// Whether the args are `hook <this engine> execute <event>`.
fn is_execute_form(args: Option<&Json>) -> bool {
    let args: Vec<&str> = args
        .and_then(Json::as_array)
        .map(|a| a.iter().filter_map(Json::as_str).collect())
        .unwrap_or_default();
    matches!(args.as_slice(), ["hook", engine, "execute", _] if *engine == ENGINE)
}

/// Whether the settings document registers a callback of the binary
/// `program` in any event.
pub(crate) fn has_callback(doc: &Json, program: &str) -> bool {
    let Some(Json::Object(events)) = doc.get("hooks") else {
        return false;
    };
    events.iter().any(|(_, groups)| {
        groups.as_array().is_some_and(|groups| {
            groups.iter().any(|group| {
                group
                    .get("hooks")
                    .and_then(Json::as_array)
                    .is_some_and(|hooks| {
                        hooks.iter().any(|hook| {
                            hook.get("command").and_then(Json::as_str) == Some(program)
                                && is_execute_form(hook.get("args"))
                        })
                    })
            })
        })
    })
}

#[cfg(test)]
#[path = "hooks.test.rs"]
mod tests;
