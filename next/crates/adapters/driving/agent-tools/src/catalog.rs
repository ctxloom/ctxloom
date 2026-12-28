//! The tools as the engine sees them: their names, descriptions and arguments, written once here,
//! and from this table both the schemas offered and the checks of what arrives are made.

use std::sync::Arc;

use rmcp::model::{JsonObject, MetaObject, Tool};
use serde_json::{json, Value};

use crate::error::ToolsError;

/// The permission tool's name: `mcp__ctxloom__approval_prompt` to Claude.
pub const APPROVAL_PROMPT: &str = "approval_prompt";

/// The tools the agent is offered, in the order listed.
pub const TOOL_NAMES: [&str; 7] = [
    "child_launch",
    "child_stop",
    "child_clear",
    "child_close",
    "message_send",
    "worker_list",
    APPROVAL_PROMPT,
];

/// The words of a way, the gentlest first.
pub const WAYS: [&str; 4] = ["wake", "steer", "urgent", "interrupt"];

pub(crate) struct Param {
    pub name: &'static str,
    /// The JSON Schema `type` word.
    pub kind: &'static str,
    pub required: bool,
    pub description: &'static str,
    pub one_of: &'static [&'static str],
}

pub(crate) struct Def {
    pub name: &'static str,
    /// The field of `ToolRequest.tool` that this tool calls, none for the permission tool, which is
    /// the rpc `AskPermission`.
    pub call: Option<&'static str>,
    pub description: &'static str,
    pub params: &'static [Param],
}

const fn text(name: &'static str, required: bool, description: &'static str) -> Param {
    Param {
        name,
        kind: "string",
        required,
        description,
        one_of: &[],
    }
}

pub(crate) const DEFS: [Def; 7] = [
    Def {
        name: "child_launch",
        call: Some("launch_child"),
        description: include_str!("../tools/child_launch.md"),
        params: &[
            text(
                "role",
                true,
                "The role it runs as, chosen by its purpose from the project's role list",
            ),
            text(
                "task",
                false,
                "Its first task (default: none; it waits for its first message)",
            ),
            text(
                "directory",
                false,
                "Where it works, when not in a worktree of its own (default: yours)",
            ),
        ],
    },
    Def {
        name: "child_stop",
        call: Some("stop_child"),
        description: include_str!("../tools/child_stop.md"),
        params: &[text(
            "child",
            true,
            "The child's name, as worker_list gives it",
        )],
    },
    Def {
        name: "child_clear",
        call: Some("clear_child"),
        description: include_str!("../tools/child_clear.md"),
        params: &[text(
            "child",
            true,
            "The child's name, as worker_list gives it",
        )],
    },
    Def {
        name: "child_close",
        call: Some("close_child"),
        description: include_str!("../tools/child_close.md"),
        params: &[
            text("child", true, "The child's name, as worker_list gives it"),
            Param {
                name: "with_children",
                kind: "boolean",
                required: false,
                description: "Close the child's own children first, and theirs before them, the deepest first. Default false: a child with open children is refused, and they are named",
                one_of: &[],
            },
        ],
    },
    Def {
        name: "message_send",
        call: Some("send_message"),
        description: include_str!("../tools/message_send.md"),
        params: &[
            text(
                "to",
                true,
                "The worker that gets it: one of your children, or your owner",
            ),
            text("text", true, "The message"),
            Param {
                name: "way",
                kind: "string",
                required: false,
                description: "How it reaches the worker. Default wake",
                one_of: &WAYS,
            },
        ],
    },
    Def {
        name: "worker_list",
        call: Some("list_workers"),
        description: include_str!("../tools/worker_list.md"),
        params: &[],
    },
    Def {
        name: APPROVAL_PROMPT,
        call: None,
        description: include_str!("../tools/approval_prompt.md"),
        params: &[
            text("tool_name", true, "The tool your engine asks to run"),
            Param {
                name: "input",
                kind: "object",
                required: true,
                description: "Its input, as your engine would run it",
                one_of: &[],
            },
            text("tool_use_id", true, "Your engine's id of the call"),
        ],
    },
];

pub(crate) fn def(name: &str) -> Result<&'static Def, ToolsError> {
    DEFS.iter()
        .find(|d| d.name == name)
        .ok_or_else(|| ToolsError::UnknownTool {
            tool: name.to_owned(),
        })
}

/// A description as offered: the file's text without the newline that ends it.
fn describe(markdown: &'static str) -> &'static str {
    markdown.trim_end_matches(['\n', '\r'])
}

fn schema(def: &Def) -> Arc<JsonObject> {
    let properties: serde_json::Map<String, Value> = def
        .params
        .iter()
        .map(|p| {
            let mut property = json!({"type": p.kind, "description": p.description});
            if !p.one_of.is_empty() {
                property["enum"] = json!(p.one_of);
            }
            (p.name.to_owned(), property)
        })
        .collect();
    let required: Vec<&str> = def
        .params
        .iter()
        .filter(|p| p.required)
        .map(|p| p.name)
        .collect();
    match json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    }) {
        Value::Object(map) => Arc::new(map),
        _ => unreachable!("an object was written"),
    }
}

/// The `_meta` that keeps a tool in the engine's prompt: Claude defers an MCP server's tools behind its
/// tool search unless a tool's `_meta` sets `anthropic/alwaysLoad`, and a child that never searched
/// believes it has no way to report. `message_send` is every child's one line to its owner. Other
/// engines ignore the key.
fn always_loaded() -> MetaObject {
    let mut meta = JsonObject::new();
    meta.insert("anthropic/alwaysLoad".to_owned(), Value::Bool(true));
    MetaObject(meta)
}

/// Each tool and the call of the door it makes: the field of `ToolRequest.tool` that it sends, or
/// none for the permission tool, which is the rpc `AskPermission`. The scenario that lists the calls of
/// the door checks that each is offered by comparing this with `door_proto::calls_offered`.
pub fn calls_of_tools() -> Vec<(&'static str, Option<&'static str>)> {
    DEFS.iter().map(|d| (d.name, d.call)).collect()
}

/// The tools offered, each with its input schema.
pub fn tools() -> Vec<Tool> {
    DEFS.iter()
        .map(|d| {
            let tool = Tool::new(d.name, describe(d.description), schema(d));
            if d.name == "message_send" {
                tool.with_meta(always_loaded())
            } else {
                tool
            }
        })
        .collect()
}

/// Whether `args` hold what `def` declares: no argument it does not declare, each of its type, and
/// each required one present.
pub(crate) fn check(def: &Def, args: &JsonObject) -> Result<(), ToolsError> {
    let tool = || def.name.to_owned();
    for (given, value) in args {
        let param = def.params.iter().find(|p| p.name == given).ok_or_else(|| {
            ToolsError::UnknownArgument {
                tool: tool(),
                argument: given.clone(),
            }
        })?;
        let fits = match param.kind {
            "string" => value.is_string(),
            "boolean" => value.is_boolean(),
            "object" => value.is_object(),
            _ => false,
        };
        if !fits {
            return Err(ToolsError::ArgumentType {
                tool: tool(),
                argument: given.clone(),
                expected: param.kind.to_owned(),
            });
        }
    }
    match def
        .params
        .iter()
        .find(|p| p.required && !args.contains_key(p.name))
    {
        Some(p) => Err(ToolsError::ArgumentMissing {
            tool: tool(),
            argument: p.name.to_owned(),
        }),
        None => Ok(()),
    }
}

/// A boolean argument that `check` has passed, or false when absent.
pub(crate) fn boolean(args: &JsonObject, name: &str) -> bool {
    args.get(name).and_then(Value::as_bool).unwrap_or(false)
}

/// A string argument that `check` has passed, or empty when absent.
pub(crate) fn string(args: &JsonObject, name: &str) -> String {
    args.get(name)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}
