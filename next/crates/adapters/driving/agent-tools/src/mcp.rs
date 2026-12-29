//! `mcp serve`: ctxloom's tools over stdio, each a call of the door. It holds no state: the runner knows
//! who calls from the key, and no tool here says it.
//!
//! - `initialize` and `tools/list` are answered from the table, reaching no runner: the engine's
//!   startup must not wait for one.
//! - Stdout is the protocol's alone.
//! - A call refused or failed is the tool's error (`isError`), its text the diagnostic's code and words;
//!   never a protocol error.
//! - The permission tool is an ask for the runner, and an ask that cannot be put is a denial, never an
//!   allowance. A call the engine cancels is dropped, and with it the ask's wait.

use std::sync::Arc;

use door_proto::agent::v1 as wire;
use file_system::Fs;
use process_env::EnvSnapshot;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    JsonObject, ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};

use crate::catalog::{self, boolean, string, APPROVAL_PROMPT};
use crate::client::{DoorClient, Patience};
use crate::error::ToolsError;
use crate::intercept::pump;
use crate::link::Link;
use crate::Say;

/// The name the server gives itself, and engines register it under.
pub const SERVER_NAME: &str = "ctxloom";

/// How long the server's runtime is given, once its input ended, to let go of what its tasks hold.
const SHUTDOWN_GRACE: std::time::Duration = std::time::Duration::from_secs(1);

/// The server over a door, saying itself as ctxloom of `version`.
pub struct Server {
    asker: Arc<DoorClient>,
    tools: Arc<DoorClient>,
    version: String,
    say: Arc<Say>,
}

impl Server {
    pub fn new(link: Link, version: &str, say: Arc<Say>) -> Server {
        Server::with_patience(link, version, say, (Patience::tool(), Patience::ask()))
    }

    /// The same, with the patience of the tools and of the ask given: a test gives none to wait.
    pub fn with_patience(
        link: Link,
        version: &str,
        say: Arc<Say>,
        (tool, ask): (Patience, Patience),
    ) -> Server {
        Server {
            asker: Arc::new(DoorClient::new(link.clone(), ask)),
            tools: Arc::new(DoorClient::new(link, tool)),
            version: version.to_owned(),
            say,
        }
    }

    fn said(&self, error: &ToolsError) -> String {
        format!(
            "{}: {}",
            coded_diagnostic::Diagnostic::code(error),
            (self.say)(error)
        )
    }
}

fn way(given: &str) -> Result<wire::Way, ToolsError> {
    match given {
        "" | "wake" => Ok(wire::Way::Wake),
        "steer" => Ok(wire::Way::Steer),
        "urgent" => Ok(wire::Way::Urgent),
        "interrupt" => Ok(wire::Way::Interrupt),
        other => Err(ToolsError::WayInvalid {
            given: other.to_owned(),
        }),
    }
}

/// The tool's call of the door, from arguments that the table has passed.
fn request(name: &str, args: &JsonObject) -> Result<wire::tool_request::Tool, ToolsError> {
    use wire::tool_request::Tool;
    Ok(match name {
        "child_launch" => Tool::LaunchChild(wire::LaunchChild {
            role: string(args, "role"),
            task: string(args, "task"),
            directory: string(args, "directory"),
        }),
        "child_stop" => Tool::StopChild(wire::StopChild {
            worker: string(args, "child"),
        }),
        "child_clear" => Tool::ClearChild(wire::ClearChild {
            worker: string(args, "child"),
        }),
        "child_close" => Tool::CloseChild(wire::CloseChild {
            worker: string(args, "child"),
            with_children: boolean(args, "with_children"),
        }),
        "message_send" => Tool::SendMessage(wire::SendMessage {
            to: string(args, "to"),
            text: string(args, "text"),
            way: way(&string(args, "way"))? as i32,
        }),
        "worker_list" => Tool::ListWorkers(wire::ListWorkers {}),
        other => {
            return Err(ToolsError::UnknownTool {
                tool: other.to_owned(),
            })
        }
    })
}

/// The tool's answer as the text the engine reads; a refusal is an error, with why and what to do.
fn rendered(answer: wire::tool_answer::Answer) -> Result<String, ToolsError> {
    use wire::tool_answer::Answer;
    let worker = |s: wire::Worker| json!({"name": s.name, "role": s.role, "orchestrator": s.orchestrator, "state": s.state});
    Ok(match answer {
        Answer::Launched(l) => match l.notes.is_empty() {
            true => json!({"launched": l.worker}),
            false => json!({"launched": l.worker, "notes": l.notes}),
        },
        Answer::Sent(s) => json!({"sent": s.message_id}),
        Answer::Stopped(s) => json!({"stopped": s.worker}),
        Answer::Cleared(c) => match c.waits {
            false => json!({"cleared": c.worker}),
            true => json!({"cleared": c.worker, "confirmed": false, "note": "the clear is recorded and will be carried out, but the run has not confirmed it yet"}),
        },
        Answer::Closed(c) => {
            let mut said = json!({"closed": c.worker});
            if !c.children.is_empty() {
                said["children_closed"] = json!(c.children);
            }
            // A worktree that the close left where it is is told, with why: the agent that closed the worker is the one to see to it.
            if !c.kept.is_empty() {
                said["worktrees_kept"] = c
                    .kept
                    .into_iter()
                    .map(|k| {
                        let mut tree = json!({"worker": k.worker, "folder": k.folder});
                        if !k.ignored.is_empty() {
                            tree["small_ignored_files"] = json!(k.ignored);
                        }
                        if !k.not_removed_why.is_empty() {
                            tree["not_removed_because"] = json!(k.not_removed_why);
                        }
                        tree
                    })
                    .collect::<Vec<_>>()
                    .into();
            }
            said
        }
        Answer::Workers(workers) => {
            json!({"workers": workers.workers.into_iter().map(worker).collect::<Vec<_>>()})
        }
        Answer::Refused(r) => {
            return Err(ToolsError::Refused {
                why: r.why,
                what_to_do: r.what_to_do,
            })
        }
    }
    .to_string())
}

/// What the person may answer to an ask, in Claude's words, and what Claude is given for each: nothing more than the allowance of
/// this one call, or its own permission update (a rule kept for the session, or in its settings file). ctxloom keeps none of it.
pub const ALLOW_ONCE: &str = "allow-once";
pub const DENY: &str = "deny";
pub const FOR_SESSION: &str = "for this session";
pub const ALWAYS: &str = "always";

/// Whether a command can be written as a rule that matches this command and no other. In Claude Code's rules (code.claude.com
/// permissions) `*` is a wildcard, `:*` at the end too, and no escape of a literal one is documented; a command is split at `&&`
/// `||` `;` `|` `|&` `&` and newlines, each part being judged alone; substitutions, redirections and escapes have meanings of their own.
/// So only a plain command is kept as a rule: printable, none of those characters, no space at either end. Any other (an agent
/// chooses the text, and would write what makes a wide rule) is allowed once or denied, never kept.
fn exact_command(command: &str) -> bool {
    const MEANS_SOMETHING: &[char] = &[
        '*', '?', '(', ')', '$', '`', '\\', ';', '&', '|', '<', '>', '\n', '\r', '\t', '{', '}',
        '[', ']', '!', '#', '~',
    ];
    !command.is_empty()
        && command == command.trim()
        && !command
            .chars()
            .any(|c| c.is_control() || MEANS_SOMETHING.contains(&c))
}

/// Whether a path can be written as a file rule that matches this file and no other: absolute, with no `.` or `..` part and no empty
/// one, and no character that a gitignore pattern gives a meaning (`* ? [ ] \\ !`) or that ends one.
fn exact_path(path: &str) -> bool {
    path.starts_with('/')
        && path.len() > 1
        && path == path.trim()
        && !path.ends_with('/')
        && path[1..]
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
        && !path
            .chars()
            .any(|c| c.is_control() || ['*', '?', '[', ']', '\\', '!'].contains(&c))
}

/// The rule that Claude keeps for a call like this one, when one can be written that matches exactly this call and nothing more.
/// - `Bash`: the command itself, when [`exact_command`]. Verified on 2.1.358: a longer command, and a compound one, are asked.
/// - `Write`, `Edit`, `MultiEdit`: `Edit` of the file, written `//absolute/path` (a single leading `/` is relative to the project).
///   `Edit` rules apply to all the built-in tools that edit files; `Write(...)` rules match nothing. Verified: the file held, its
///   neighbour was asked.
/// - Every other tool (`Read`, which is not asked inside the project, `NotebookEdit`, whose rule is not covered by `Edit`, the rest):
///   none, so only allow-once and deny are offered.
pub(crate) fn rule_update(tool: &str, input: &Value, destination: &str) -> Option<Value> {
    let (name, content) = match tool {
        "Bash" => {
            let command = input.get("command")?.as_str()?;
            (tool, exact_command(command).then(|| command.to_owned())?)
        }
        "Write" | "Edit" | "MultiEdit" => {
            let path = input.get("file_path")?.as_str()?;
            ("Edit", exact_path(path).then(|| format!("/{path}"))?)
        }
        _ => return None,
    };
    Some(json!({
        "type": "addRules",
        "rules": [{"toolName": name, "ruleContent": content}],
        "behavior": "allow",
        "destination": destination,
    }))
}

/// The options of an ask: allow it once, say no, and, where Claude can keep a rule for the call, "for this session" and "always".
pub(crate) fn options(tool: &str, input: &Value) -> Vec<String> {
    let mut options = vec![ALLOW_ONCE.to_owned()];
    if rule_update(tool, input, "session").is_some() {
        options.push(FOR_SESSION.to_owned());
        options.push(ALWAYS.to_owned());
    }
    options.push(DENY.to_owned());
    options
}

/// Claude's answer to its permission prompt, in the verified shape. The option the person chose says whether it is a permission
/// update that goes back with the allowance.
fn verdict(answer: wire::ask_answer::Answer, tool: &str, asked: &Value) -> Value {
    use wire::ask_answer::Answer;
    match answer {
        Answer::Allowed(allowed) => {
            // What may run is what the runner says; the engine's own input stands when the runner
            // sent none that reads as a JSON object.
            let input = serde_json::from_slice::<Value>(&allowed.input)
                .ok()
                .filter(Value::is_object)
                .unwrap_or_else(|| asked.clone());
            let mut shown = json!({"behavior": "allow", "updatedInput": input});
            let update = match allowed.option.as_str() {
                FOR_SESSION => rule_update(tool, asked, "session"),
                ALWAYS => rule_update(tool, asked, "localSettings"),
                _ => None,
            };
            if let Some(update) = update {
                shown["updatedPermissions"] = json!([update]);
            }
            shown
        }
        Answer::Denied(denied) => json!({"behavior": "deny", "message": denied.why}),
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        let mut implementation = Implementation::from_build_env();
        implementation.name = SERVER_NAME.to_owned();
        implementation.version = self.version.clone();
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info = implementation;
        info
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(catalog::tools()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let args = request.arguments.unwrap_or_default();
        let answered = match catalog::def(request.name.as_ref()) {
            Err(e) => Err(e),
            Ok(def) => match catalog::check(def, &args) {
                Err(e) => Err(e),
                Ok(()) if def.name == APPROVAL_PROMPT => self.prompt(&args, &context).await,
                Ok(()) => self.use_tool(def.name, &args).await,
            },
        };
        Ok(match answered {
            Ok(Some(text)) => CallToolResult::success(vec![ContentBlock::text(text)]),
            // The engine cancelled the call: it waits for no answer.
            Ok(None) => CallToolResult::success(Vec::new()),
            Err(error) => CallToolResult::error(vec![ContentBlock::text(self.said(&error))]),
        }
        .into())
    }
}

impl Server {
    async fn use_tool(&self, name: &str, args: &JsonObject) -> Result<Option<String>, ToolsError> {
        let call = request(name, args)?;
        rendered(self.tools.tool(call).await?).map(Some)
    }

    /// `approval_prompt`: the ask put to the runner, waited on, and answered as Claude reads an answer.
    /// Claude's own id of the call is the ask's call id, so the same call asked again is the same ask.
    async fn prompt(
        &self,
        args: &JsonObject,
        context: &RequestContext<RoleServer>,
    ) -> Result<Option<String>, ToolsError> {
        let input = args.get("input").cloned().unwrap_or(Value::Null);
        let tool_use_id = string(args, "tool_use_id");
        let call_id = (!tool_use_id.is_empty()).then(|| format!("ask-{tool_use_id}"));
        let tool_name = string(args, "tool_name");
        let asked = self.asker.ask(
            call_id,
            &tool_name,
            input.to_string().into_bytes(),
            options(&tool_name, &input),
        );
        let answer = tokio::select! {
            answer = asked => answer,
            () = context.ct.cancelled() => return Ok(None),
        };
        let shown = match answer {
            Ok(answer) => verdict(answer, &tool_name, &input),
            // An ask that could not be put is not an allowance.
            Err(error) => json!({"behavior": "deny", "message": self.said(&error)}),
        };
        Ok(Some(shown.to_string()))
    }
}

/// The server's output, as bytes sent to the task that holds the real output.
struct Lines(tokio::sync::mpsc::UnboundedSender<Vec<u8>>);

impl AsyncWrite for Lines {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
        bytes: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        let sent = self.0.send(bytes.to_vec()).map(|()| bytes.len());
        std::task::Poll::Ready(sent.map_err(|_| std::io::ErrorKind::BrokenPipe.into()))
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        _: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::task::Poll::Ready(Ok(()))
    }
}

/// Serves `server` over `input` and `output` until the input ends.
pub async fn serve_over<R, W>(server: Server, input: R, mut output: W) -> Result<(), ToolsError>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let failed = |detail: String| ToolsError::McpFailed {
        ext_err_txt: detail,
    };
    let (lines, mut written) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    let writing = tokio::spawn(async move {
        while let Some(bytes) = written.recv().await {
            output.write_all(&bytes).await?;
            output.flush().await?;
        }
        Ok::<(), std::io::Error>(())
    });
    let (feed, fed) = tokio::io::duplex(1 << 16);
    let answers = lines.clone();
    tokio::spawn(pump(input, feed, move |answered: String| {
        let _ = answers.send(answered.into_bytes());
    }));
    let running = server
        .serve((fed, Lines(lines)))
        .await
        .map_err(|e| failed(e.to_string()))?;
    running.waiting().await.map_err(|e| failed(e.to_string()))?;
    // The server is done and its sender with it: what is queued is written, and then the task ends.
    writing
        .await
        .map_err(|e| failed(e.to_string()))?
        .map_err(|e| failed(e.to_string()))
}

/// The entry point `ctxloom-next` calls for `mcp serve`: ctxloom's tools over this process's stdio,
/// until its input ends.
pub fn run_mcp(
    env: &EnvSnapshot,
    fs: &dyn Fs,
    version: &str,
    say: Arc<Say>,
) -> Result<(), ToolsError> {
    let link = Link::from_environment(env, fs)?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| ToolsError::McpFailed {
            ext_err_txt: e.to_string(),
        })?;
    let served = runtime.block_on(serve_over(
        Server::new(link, version, say),
        tokio::io::stdin(),
        tokio::io::stdout(),
    ));
    // What a call still holds (a call in flight, a blocking read of stdin) is let go within a bound,
    // never waited on: the server ends with its input.
    runtime.shutdown_timeout(SHUTDOWN_GRACE);
    served
}
