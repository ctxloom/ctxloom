//! The tools (S46) as the engine sees them, and each call translated to the
//! session's client use cases. A tool's arguments are read here; its answer
//! is the daemon's resource as proto3 JSON text.
//!
//! `child_launch` (slice 4 U3, owner ruling s4-Q1) is the session's own
//! child's launch, one `LaunchChild` the daemon seals, as `session launch` is
//! the user's. `approval_prompt` (step 8 U4) is a claude engine's
//! permission prompt, served by the server itself (it waits, and hears a
//! cancel: `crate::approval`).

use std::fmt;
use std::sync::Arc;

use crate::compact;
use coded_diagnostic::{code, Arg, Diagnostic};
use daemon_api_client::{CallError, Caller, Daemons, Launch};
use daemon_proto::v1;
use rmcp::model::{JsonObject, Tool};
use serde_json::{json, Value};

/// The approval tool's name: `mcp__ctxloom__approval_prompt` to claude.
pub const APPROVAL_PROMPT: &str = "approval_prompt";

/// The test build's tool whose session removal asks to confirm (step 10c
/// U11): callable, never listed.
#[cfg(feature = "test-support")]
pub const TEST_REMOVE_SESSION: &str = "test_remove_session";

/// The test build's tool whose fragment's creation asks for its text, an
/// Edit need (step 10c U11, QUESTIONS.md 7): callable, never listed.
#[cfg(feature = "test-support")]
pub const TEST_CREATE_FRAGMENT: &str = "test_create_fragment";

/// The names of the tools offered, in the order listed.
pub const TOOL_NAMES: [&str; 11] = [
    "session_list",
    "session_show",
    "transcript_show",
    "context_assemble",
    "child_launch",
    "message_send",
    "child_close",
    "child_clear",
    "child_repurpose",
    "child_retitle",
    APPROVAL_PROMPT,
];

/// A JSON Schema object of `properties`, `required` named.
fn schema(properties: Value, required: &[&str]) -> Arc<JsonObject> {
    let doc = json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    });
    match doc {
        Value::Object(map) => Arc::new(map),
        _ => unreachable!("an object was written"),
    }
}

/// A session argument: a harp of the caller's project, or a full name.
fn session_property(what: &str) -> Value {
    json!({
        "type": "string",
        "description": format!("{what}: a session's harp in this project, or its full name projects/<project>/sessions/<session>"),
    })
}

/// Each tool's description, the owner's approved text (2026-11-14), kept as
/// Markdown beside the crate (`tools/<tool>.md`) and embedded when it is
/// compiled: nothing is read at run time.
const SESSION_LIST: &str = include_str!("../tools/session_list.md");
const SESSION_SHOW: &str = include_str!("../tools/session_show.md");
const TRANSCRIPT_SHOW: &str = include_str!("../tools/transcript_show.md");
const CONTEXT_ASSEMBLE: &str = include_str!("../tools/context_assemble.md");
// The owner's approved text (slice 4 U3), with step 8's sentence on
// `project` (texts.md §7, D14), accepted verbatim (owner, 2026-11-16; reviewed before release).
// Its sentence on a child's denied tools approved by the owner (2026-12-02); its closing
// sentence on `agent` is a DRAFT, for the owner's approval.
const CHILD_LAUNCH: &str = include_str!("../tools/child_launch.md");
const MESSAGE_SEND: &str = include_str!("../tools/message_send.md");
const CHILD_CLOSE: &str = include_str!("../tools/child_close.md");
const CHILD_CLEAR: &str = include_str!("../tools/child_clear.md");
// A DRAFT, for the owner's approval.
const CHILD_REPURPOSE: &str = include_str!("../tools/child_repurpose.md");
// A DRAFT, for the owner's approval.
const CHILD_RETITLE: &str = include_str!("../tools/child_retitle.md");
// texts.md §1 (D14), accepted verbatim (owner, 2026-11-16; reviewed before release).
const APPROVAL_PROMPT_TEXT: &str = include_str!("../tools/approval_prompt.md");

/// A description as offered: the file's text without the newline that ends
/// it, so it is the approved text byte for byte.
fn describe(markdown: &'static str) -> &'static str {
    markdown.trim_end_matches(['\n', '\r'])
}

/// The `_meta` that keeps a tool in the engine's prompt: claude defers an MCP
/// server's tools behind its tool search unless a tool's `_meta` sets
/// `anthropic/alwaysLoad` (claude 2.1.340), and a child that never searched
/// believes it has no way to report. `message_send` is every child's one line
/// to its owner, so it alone is always loaded; the rest stay deferred, which
/// keeps each session's context small. Other engines ignore the key.
fn always_loaded() -> rmcp::model::MetaObject {
    let mut meta = JsonObject::new();
    meta.insert("anthropic/alwaysLoad".to_string(), Value::Bool(true));
    rmcp::model::MetaObject(meta)
}

/// The tool that launches a child.
pub const LAUNCH_TOOL: &str = "child_launch";

/// Whether a session whose grant lets it hold `delegation_limit` open children
/// (none known: no grant says otherwise) is offered the tool `name`: every
/// tool but the one that launches a child, which a session granted none (a
/// limit of 0) is never offered.
pub fn offers(delegation_limit: Option<u32>, name: &str) -> bool {
    !(name == LAUNCH_TOOL && delegation_limit == Some(0))
}

/// The tools offered, each with its input schema.
pub fn tools() -> Vec<Tool> {
    tools_offered(None)
}

/// The tools offered a session whose grant lets it hold `delegation_limit`
/// open children ([`offers`]).
pub fn tools_offered(delegation_limit: Option<u32>) -> Vec<Tool> {
    let mut offered = vec![
        Tool::new(
            "session_list",
            describe(SESSION_LIST),
            schema(
                json!({
                    "all": {"type": "boolean", "description": "Every project's sessions, not only this one's"},
                    "ended": {"type": "boolean", "description": "Include the ended sessions, left out by default"}
                }),
                &[],
            ),
        ),
        Tool::new(
            "session_show",
            describe(SESSION_SHOW),
            schema(
                json!({
                    "session": session_property("The session"),
                    "tags": {"type": "boolean", "description": "Include the session's tags, left out by default"}
                }),
                &["session"],
            ),
        ),
        Tool::new(
            "transcript_show",
            describe(TRANSCRIPT_SHOW),
            schema(
                json!({"session": session_property("The session")}),
                &["session"],
            ),
        ),
        Tool::new(
            "context_assemble",
            describe(CONTEXT_ASSEMBLE),
            schema(
                json!({
                    "bundles": {"type": "array", "items": {"type": "string"}, "description": "The fragment names the premise index lists"},
                    "tags": {"type": "array", "items": {"type": "string"}, "description": "Tags whose fragments to load too"}
                }),
                &["bundles"],
            ),
        ),
        Tool::new(
            "child_launch",
            describe(CHILD_LAUNCH),
            schema(
                json!({
                    "name": {"type": "string", "description": "The child's name, a harp (default: one minted)"},
                    "agent": {"type": "string", "description": "The agent it runs as, chosen by its purpose from the project's agent list"},
                    "task": {"type": "string", "description": "Its first task (default: none; it waits for its first message)"},
                    "project": {"type": "string", "description": "The directory of the ctxloom project the child works in, relative to your project's root; omit it for your own project."},
                    "title": {"type": "string", "description": "The child's title, a few words (default: generated from its first prompt)"},
                    "runtime": {"type": "string", "description": "Where the child's process runs, one of the daemon's runtime words; never less contained than yours"},
                    "workspace": {"type": "string", "enum": ["none", "worktree"], "description": "Where the child's files are: your checkout, or a worktree of it"}
                }),
                &["agent", "runtime", "workspace"],
            ),
        ),
        Tool::new(
            "message_send",
            describe(MESSAGE_SEND),
            schema(
                json!({
                    "to": {"type": "string", "description": "Who gets it: a session's harp in this project, its full name projects/<project>/sessions/<session>, or `parent` for your owner"},
                    "text": {"type": "string", "description": "The message"},
                    "delivery": {"type": "string", "enum": ["wake", "steer", "urgent", "interrupt"], "description": "Default wake"},
                    "in_reply_to": {"type": "string", "description": "The id of the message you answer"}
                }),
                &["to", "text"],
            ),
        )
        .with_meta(always_loaded()),
    ];
    offered.extend(child_tools());
    offered.push(
Tool::new(
            APPROVAL_PROMPT,
            describe(APPROVAL_PROMPT_TEXT),
            schema(
                json!({
                    "tool_name": {"type": "string", "description": "The tool your engine asks to run"},
                    "input": {"type": "object", "description": "Its input, as your engine would run it"},
                    "tool_use_id": {"type": "string", "description": "Your engine's id of the call"}
                }),
                &["tool_name", "input", "tool_use_id"],
            ),
        ),
    );
    offered.retain(|tool| offers(delegation_limit, &tool.name));
    offered
}

/// The tools that act on the caller's children, beside `child_launch`.
fn child_tools() -> Vec<Tool> {
    vec![
        Tool::new(
            "child_close",
            describe(CHILD_CLOSE),
            schema(json!({"child": session_property("The child")}), &["child"]),
        ),
        Tool::new(
            "child_clear",
            describe(CHILD_CLEAR),
            schema(json!({"child": session_property("The child")}), &["child"]),
        ),
        Tool::new(
            "child_repurpose",
            describe(CHILD_REPURPOSE),
            schema(
                json!({
                    "child": session_property("The child"),
                    "title": {"type": "string", "description": "What it now does, in a few words: its new title"},
                    "task": {"type": "string", "description": "Its new task, sent to it as a wake"}
                }),
                &["child", "title", "task"],
            ),
        ),
        Tool::new(
            "child_retitle",
            describe(CHILD_RETITLE),
            schema(json!({"child": session_property("The child")}), &["child"]),
        ),
    ]
}

/// Why a tool's arguments were not taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolArgs {
    /// A required argument is absent, or not of its type.
    Missing { tool: String, argument: String },
    /// No tool of that name is offered.
    Unknown { tool: String },
    /// A delivery that is none of the four words.
    Delivery { given: String },
    /// `child_launch` named no agent: a session chooses its child's agent by
    /// purpose, and the project's default is the user's. `agents` lists each
    /// agent, one per line, with what it is for.
    AgentRequired { agents: String },
    /// An argument the tool's schema does not declare.
    UnknownArgument { tool: String, argument: String },
    /// An argument not of the type the tool's schema declares.
    ArgumentType {
        tool: String,
        argument: String,
        expected: String,
    },
}

impl fmt::Display for ToolArgs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl std::error::Error for ToolArgs {}

impl Diagnostic for ToolArgs {
    fn code(&self) -> &str {
        match self {
            ToolArgs::Missing { .. } => code!("argument-missing"),
            ToolArgs::Unknown { .. } => code!("unknown-tool"),
            ToolArgs::Delivery { .. } => code!("delivery-invalid"),
            ToolArgs::AgentRequired { .. } => code!("agent-required"),
            ToolArgs::UnknownArgument { .. } => code!("unknown-argument"),
            ToolArgs::ArgumentType { .. } => code!("argument-type"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            ToolArgs::Missing { tool, argument } => vec![
                ("tool", tool.as_str().into()),
                ("argument", argument.as_str().into()),
            ],
            ToolArgs::Unknown { tool } => vec![("tool", tool.as_str().into())],
            ToolArgs::Delivery { given } => vec![("given", given.as_str().into())],
            ToolArgs::AgentRequired { agents } => vec![("agents", agents.as_str().into())],
            ToolArgs::UnknownArgument { tool, argument } => vec![
                ("tool", tool.as_str().into()),
                ("argument", argument.as_str().into()),
            ],
            ToolArgs::ArgumentType {
                tool,
                argument,
                expected,
            } => vec![
                ("tool", tool.as_str().into()),
                ("argument", argument.as_str().into()),
                ("expected", expected.as_str().into()),
            ],
        }
    }
}

/// Whether `value` is of the JSON Schema `type` word `expected`.
fn is_of_type(value: &Value, expected: &str) -> bool {
    match expected {
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "object" => value.is_object(),
        "array" => value.is_array(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "null" => value.is_null(),
        _ => true,
    }
}

/// `args` held to `tool`'s own declared input schema: every key is one of
/// its `properties`, and each is of the `type` declared there (an array's
/// items of their `items.type`). The schema offered by `tools()` is the one
/// read, so what a tool declares and what it takes cannot drift apart. A
/// tool that is not offered (the test build's) declares nothing to check.
/// The check holds only the schema keywords the tools use: `properties`,
/// `type` and `items.type`.
pub(crate) fn check_arguments(tool: &str, args: &JsonObject) -> Result<(), ToolArgs> {
    let Some(offered) = tools().into_iter().find(|t| t.name == tool) else {
        return Ok(());
    };
    let declared = offered
        .input_schema
        .get("properties")
        .and_then(Value::as_object);
    for (name, value) in args {
        let Some(property) = declared.and_then(|d| d.get(name)) else {
            return Err(ToolArgs::UnknownArgument {
                tool: tool.to_string(),
                argument: name.clone(),
            });
        };
        let wrong = |expected: &str| ToolArgs::ArgumentType {
            tool: tool.to_string(),
            argument: name.clone(),
            expected: expected.to_string(),
        };
        let Some(expected) = property.get("type").and_then(Value::as_str) else {
            continue;
        };
        if !is_of_type(value, expected) {
            return Err(wrong(expected));
        }
        let item_type = property.pointer("/items/type").and_then(Value::as_str);
        if let (Some(item_type), Value::Array(items)) = (item_type, value) {
            if !items.iter().all(|item| is_of_type(item, item_type)) {
                return Err(wrong(expected));
            }
        }
    }
    Ok(())
}

/// Why a call came to nothing, as its tool says it.
pub(crate) type Refused = Box<dyn Diagnostic + Send + Sync>;

/// The text argument `name` of `tool`.
pub(crate) fn text<'a>(tool: &str, args: &'a JsonObject, name: &str) -> Result<&'a str, ToolArgs> {
    args.get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| ToolArgs::Missing {
            tool: tool.to_string(),
            argument: name.to_string(),
        })
}

/// The list-of-text argument `name` (absent: empty unless `required`).
pub(crate) fn texts(
    tool: &str,
    args: &JsonObject,
    name: &str,
    required: bool,
) -> Result<Vec<String>, ToolArgs> {
    let missing = || ToolArgs::Missing {
        tool: tool.to_string(),
        argument: name.to_string(),
    };
    match args.get(name) {
        None if !required => Ok(Vec::new()),
        None => Err(missing()),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(str::to_string).ok_or_else(missing))
            .collect(),
        Some(_) => Err(missing()),
    }
}

/// A message's JSON text: the proto3 JSON of a resource the tool answers whole
/// (a transcript, an assembled context). Session answers go through `compact`.
fn json_text<T: serde::Serialize>(message: &T) -> String {
    serde_json::to_string(message).unwrap_or_default()
}

/// The id a write is answered under, `{id_field: id}`; a write held for want
/// of a daemon is answered `queued{key}` with its notice besides, neither
/// success nor error: the agent learns it is queued, not done.
fn answered_id(id_field: &str, written: &daemon_api_client::Written) -> String {
    let mut answer = json!({ id_field: written.id });
    if let Some(queued) = &written.queued {
        answer["queued"] = json!({"key": queued.key});
        answer["notice"] = json!({"code": queued.notice.code, "text": queued.notice.text});
    }
    answer.to_string()
}

/// A message's answer, `{message_id}` as [`answered_id`] has it; when the
/// target's engine could not honour the `asked` delivery exactly, also
/// `lowered` naming what was asked and the nearest less urgent kind it was
/// delivered as, so the sender sees it was lowered; and `duplicate` when the
/// daemon already held the message id, so a resend is never taken for a
/// first send.
fn answered_message(written: &daemon_api_client::Written, asked: &str) -> String {
    let mut answer: Value =
        serde_json::from_str(&answered_id("message_id", written)).unwrap_or_else(|_| json!({}));
    if let Some(delivered) = written.lowered_from(asked) {
        answer["lowered"] = json!({"requested": asked, "delivered": delivered});
    }
    if !written.applied && written.queued.is_none() {
        answer["duplicate"] = json!(true);
    }
    answer.to_string()
}

/// The engine, asked a question (step 10c U11): the rmcp peer of the call,
/// or a test's stand-in.
pub(crate) trait Elicit: Sync {
    /// Whether the engine said it can be asked (MCP's `elicitation`
    /// capability, form mode).
    fn can(&self) -> bool;

    /// The elicitation `params` (`elicitation/create`'s) asked of the
    /// engine: its `action` and the `content` it answered with; none when
    /// the question could not be put.
    fn ask(
        &self,
        params: Value,
    ) -> impl std::future::Future<Output = Option<(String, Option<Value>)>> + Send;
}

/// `needs`, a preview's, presented to the engine through `elicit`, each as
/// an elicitation: the apply's answers, or none when the write is declined
/// (a required need the engine cannot be asked, or did not answer).
pub(crate) async fn answers<E: Elicit>(elicit: &E, needs: &[v1::Need]) -> Option<Vec<v1::Answer>> {
    let mut answers = Vec::new();
    for need in needs {
        let asked = crate::elicit::request_of(need).filter(|_| elicit.can());
        let answered = match asked {
            Some(params) => match elicit.ask(params).await {
                Some((action, content)) => {
                    crate::elicit::answer_of(need, &action, content.as_ref())
                }
                None => crate::elicit::answer_of(need, "cancel", None),
            },
            None => crate::elicit::answer_of(need, "cancel", None),
        };
        match answered {
            crate::elicit::Answered::Answer(answer) => answers.push(answer),
            crate::elicit::Answered::Skipped => {}
            crate::elicit::Answered::Declined => return None,
        }
    }
    Some(answers)
}

/// What a client that can ask a person can present (needs.proto): it asks,
/// and never puts a program on a terminal.
#[cfg(feature = "test-support")]
fn presentable() -> Option<v1::Presentable> {
    Some(v1::Presentable {
        can_ask: true,
        can_launch: false,
    })
}

/// What a call came to: its text contents, or why it was not answered;
/// a question its daemon call asks is put to the engine through `elicit`.
pub(crate) async fn dispatch<D: Daemons, E: Elicit>(
    caller: &Caller<D>,
    elicit: &E,
    tool: &str,
    args: &JsonObject,
) -> Result<Vec<String>, Refused> {
    let refused = |e: ToolArgs| -> Refused { Box::new(e) };
    let failed = |e: CallError| -> Refused { Box::new(e) };
    check_arguments(tool, args).map_err(refused)?;
    match tool {
        "session_list" => {
            let all = args.get("all").and_then(Value::as_bool).unwrap_or(false);
            let ended = args.get("ended").and_then(Value::as_bool).unwrap_or(false);
            let listed = caller.list_sessions(all, ended).await.map_err(failed)?;
            Ok(vec![compact::listed(&listed).to_string()])
        }
        "session_show" => {
            let session = text(tool, args, "session").map_err(refused)?;
            let with_tags = args.get("tags").and_then(Value::as_bool).unwrap_or(false);
            let shown = caller.get_session(session).await.map_err(failed)?;
            Ok(vec![compact::shown(&shown, with_tags).to_string()])
        }
        "transcript_show" => {
            let session = text(tool, args, "session").map_err(refused)?;
            let transcript = caller.get_transcript(session).await.map_err(failed)?;
            Ok(vec![json_text(&transcript)])
        }
        "context_assemble" => {
            let fragments = texts(tool, args, "bundles", true).map_err(refused)?;
            let tags = texts(tool, args, "tags", false).map_err(refused)?;
            let mut assembled = caller.assemble(fragments, tags).await.map_err(failed)?;
            // The index is this edge's to render (E2), on the launch whose
            // session calls the tool (s3-Q5).
            daemon_api_client::render_premise_index(
                &mut assembled,
                daemon_api_client::Shown::Launch,
            );
            Ok(vec![json_text(&assembled)])
        }
        "child_launch" => launch(caller, args).await,
        "message_send" => {
            let to = text(tool, args, "to").map_err(refused)?;
            let body = text(tool, args, "text").map_err(refused)?;
            let delivery = match args.get("delivery").and_then(Value::as_str) {
                None => daemon_api_client::delivery_of("wake"),
                Some(word) => daemon_api_client::delivery_of(word),
            }
            .ok_or_else(|| {
                refused(ToolArgs::Delivery {
                    given: args
                        .get("delivery")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                })
            })?;
            let reply = args.get("in_reply_to").and_then(Value::as_str);
            let target = match to {
                "parent" => caller.parent().await.map_err(failed)?,
                other => other.to_string(),
            };
            let written = caller
                .message(&target, delivery, body, None, reply)
                .await
                .map_err(failed)?;
            let asked = args
                .get("delivery")
                .and_then(Value::as_str)
                .unwrap_or("wake");
            Ok(vec![
                compact::touched(&written.session).to_string(),
                answered_message(&written, asked),
            ])
        }
        "child_close" => {
            let child = text(tool, args, "child").map_err(refused)?;
            // D16 (S40): a close that takes children with it asks first.
            let needs = caller.close_needs(child).await.map_err(failed)?;
            if answers(elicit, &needs).await.is_none() {
                return Ok(vec![format!(
                    "\"{child}\" was not closed: its close takes its children with it, and that was not confirmed"
                )]);
            }
            let written = caller.close(child).await.map_err(failed)?;
            Ok(vec![compact::closed(&written.session).to_string()])
        }
        // The test build's tools (step 10c U11, QUESTIONS.md 7).
        #[cfg(feature = "test-support")]
        TEST_REMOVE_SESSION | TEST_CREATE_FRAGMENT => test_tool(caller, elicit, tool, args).await,
        "child_clear" => {
            let child = text(tool, args, "child").map_err(refused)?;
            let written = caller.clear(child).await.map_err(failed)?;
            Ok(vec![
                compact::touched(&written.session).to_string(),
                json!({"clear_id": written.id}).to_string(),
            ])
        }
        "child_repurpose" => repurpose(caller, args).await,
        "child_retitle" => retitle(caller, args).await,
        other => Err(refused(ToolArgs::Unknown {
            tool: other.to_string(),
        })),
    }
}

/// `child_launch`: a child launched, answered with it as the daemon has it.
async fn launch<D: Daemons>(caller: &Caller<D>, args: &JsonObject) -> Result<Vec<String>, Refused> {
    let optional = |name: &str| args.get(name).and_then(Value::as_str);
    let Some(agent) = optional("agent").filter(|agent| !agent.is_empty()) else {
        let agents = caller
            .agents()
            .await
            .map_err(|e: CallError| -> Refused { Box::new(e) })?;
        return Err(Box::new(ToolArgs::AgentRequired {
            agents: agents_listed(&agents),
        }));
    };
    let launch = Launch {
        owner: None,
        harp: optional("name").map(str::to_string),
        engine: String::new(),
        agent: agent.to_string(),
        task: optional("task").unwrap_or_default().to_string(),
        project: optional("project").map(str::to_string),
        title: optional("title").map(str::to_string),
        runtime: text("child_launch", args, "runtime")
            .map_err(|e| -> Refused { Box::new(e) })?
            .to_string(),
        workspace: text("child_launch", args, "workspace")
            .map_err(|e| -> Refused { Box::new(e) })?
            .to_string(),
    };
    let written = caller
        .launch(&launch)
        .await
        .map_err(|e: CallError| -> Refused { Box::new(e) })?;
    Ok(vec![compact::listed_one(&written.session).to_string()])
}

/// The agents a refusal names, one per line: `id: what it is for`, or the id
/// alone for an agent that says nothing of itself.
fn agents_listed(agents: &[(String, String)]) -> String {
    agents
        .iter()
        .map(|(id, description)| match description.is_empty() {
            true => id.clone(),
            false => format!("{id}: {description}"),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `child_retitle`: the shared client's retitle of the child, answered with
/// the child and the request's id.
async fn retitle<D: Daemons>(
    caller: &Caller<D>,
    args: &JsonObject,
) -> Result<Vec<String>, Refused> {
    let child = text("child_retitle", args, "child").map_err(|e| -> Refused { Box::new(e) })?;
    let written = caller
        .retitle(child)
        .await
        .map_err(|e: CallError| -> Refused { Box::new(e) })?;
    Ok(vec![
        compact::touched(&written.session).to_string(),
        answered_id("retitle_id", &written),
    ])
}

/// `child_repurpose`: the child cleared, titled and given its task in one
/// call, answered with the child and the call's id.
async fn repurpose<D: Daemons>(
    caller: &Caller<D>,
    args: &JsonObject,
) -> Result<Vec<String>, Refused> {
    let tool = "child_repurpose";
    let refused = |e: ToolArgs| -> Refused { Box::new(e) };
    let child = text(tool, args, "child").map_err(refused)?;
    let title = text(tool, args, "title").map_err(refused)?;
    let task = text(tool, args, "task").map_err(refused)?;
    let written = caller
        .repurpose(child, title, task)
        .await
        .map_err(|e: CallError| -> Refused { Box::new(e) })?;
    Ok(vec![
        compact::touched(&written.session).to_string(),
        json!({"repurpose_id": written.id}).to_string(),
    ])
}

/// The test build's tools (step 10c U11, QUESTIONS.md 7): a write whose
/// preview asks, presented to the engine and applied with its answers.
/// Never listed.
#[cfg(feature = "test-support")]
async fn test_tool<D: Daemons, E: Elicit>(
    caller: &Caller<D>,
    elicit: &E,
    tool: &str,
    args: &JsonObject,
) -> Result<Vec<String>, Refused> {
    let refused = |e: ToolArgs| -> Refused { Box::new(e) };
    let failed = |e: CallError| -> Refused { Box::new(e) };
    match tool {
        TEST_REMOVE_SESSION => {
            let harp = text(tool, args, "session").map_err(refused)?;
            let asked = v1::DeleteSessionRequest {
                validate_only: true,
                caller: v1::Caller::of(None, presentable()),
                ..v1::DeleteSessionRequest::default()
            };
            let preview = caller.delete_session(harp, asked).await.map_err(failed)?;
            let Some(answers) = answers(elicit, &preview.needs).await else {
                return Ok(vec![format!("\"{harp}\" was not removed")]);
            };
            let apply = v1::DeleteSessionRequest {
                etag: preview.etag,
                answers,
                caller: v1::Caller::of(None, presentable()),
                ..v1::DeleteSessionRequest::default()
            };
            let done = caller.delete_session(harp, apply).await.map_err(failed)?;
            Ok(vec![json_text(&done)])
        }
        TEST_CREATE_FRAGMENT => {
            let bundle = text(tool, args, "bundle").map_err(refused)?;
            let id = text(tool, args, "fragment").map_err(refused)?;
            let ask = |validate_only: bool, answers: Vec<v1::Answer>| v1::CreateFragmentRequest {
                fragment_id: id.to_string(),
                fragment: Some(v1::Fragment::default()),
                validate_only,
                answers,
                caller: v1::Caller::of(None, presentable()),
                ..v1::CreateFragmentRequest::default()
            };
            let preview = caller
                .create_fragment(bundle, ask(true, Vec::new()))
                .await
                .map_err(failed)?;
            let Some(answers) = answers(elicit, &preview.needs).await else {
                return Ok(vec![format!("\"{id}\" was not created")]);
            };
            let made = caller
                .create_fragment(bundle, ask(false, answers))
                .await
                .map_err(failed)?;
            Ok(vec![json_text(&made)])
        }
        other => Err(refused(ToolArgs::Unknown {
            tool: other.to_string(),
        })),
    }
}

#[cfg(test)]
#[path = "tools.test.rs"]
mod tests;
