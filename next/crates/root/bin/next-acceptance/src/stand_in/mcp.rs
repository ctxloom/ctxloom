//! A client of an MCP server over stdio, as claude is of those in its `--mcp-config`: the same lines, in the same order, as the
//! recorded client of `ctxloom-acceptance` (claude 2.1.322): a `server/discover` probe, `initialize`, the `initialized`
//! notification, then `tools/call`.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value};

pub struct McpClient {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

/// What a tool answered: its text, and whether it said it failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolText {
    pub text: String,
    pub is_error: bool,
}

/// A server's program, its arguments and its environment.
pub type Entry = (String, Vec<String>, Vec<(String, String)>);

/// The server entry of `mcp_config` named `name`, or the only one when `name` is empty: its program, arguments and environment.
pub fn entry(mcp_config: &Value, name: &str) -> Option<Entry> {
    let servers = mcp_config.get("mcpServers")?.as_object()?;
    let server = match name {
        "" => servers.values().next()?,
        name => servers.get(name)?,
    };
    let command = server.get("command")?.as_str()?.to_string();
    let args = server
        .get("args")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let env = server
        .get("env")
        .and_then(Value::as_object)
        .map(|o| {
            o.iter()
                .filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string())))
                .collect()
        })
        .unwrap_or_default();
    Some((command, args, env))
}

impl McpClient {
    pub fn start(
        command: &str,
        args: &[String],
        env: &[(String, String)],
    ) -> Result<McpClient, String> {
        let mut child = Command::new(command)
            .args(args)
            .envs(env.iter().cloned())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(match std::env::var_os("CTXLOOM_NEXT_TEST_HOME") {
                Some(home) => std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(std::path::Path::new(&home).join("mcp-stderr.log"))
                    .map_or_else(|_| Stdio::null(), Stdio::from),
                None => Stdio::null(),
            })
            .spawn()
            .map_err(|e| format!("cannot start {command}: {e}"))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("no stdout")?);
        let mut client = McpClient {
            child,
            stdin,
            stdout,
            next_id: 1,
        };
        client.send(&json!({"jsonrpc":"2.0","id":"server-discover-probe-1","method":"server/discover","params":{}}))?;
        client.hear("server-discover-probe-1")?;
        let id = client.take_id();
        client.send(
            &json!({"jsonrpc":"2.0","id":id,"method":"initialize","params":{
            "protocolVersion":"2025-11-25","capabilities":{},
            "clientInfo":{"name":"claude-code","version":"2.1.322"}}}),
        )?;
        client.hear(&id.to_string())?;
        client.send(&json!({"jsonrpc":"2.0","method":"notifications/initialized"}))?;
        Ok(client)
    }

    fn take_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn send(&mut self, message: &Value) -> Result<(), String> {
        writeln!(self.stdin, "{message}").map_err(|e| format!("the server is gone: {e}"))
    }

    /// Reads lines until the answer to `id`; a line that is no answer to it is passed over.
    fn hear(&mut self, id: &str) -> Result<Value, String> {
        loop {
            let mut line = String::new();
            let n = self
                .stdout
                .read_line(&mut line)
                .map_err(|e| format!("the server is gone: {e}"))?;
            if n == 0 {
                return Err("the server closed its output".into());
            }
            let Ok(value) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let said = match value.get("id") {
                Some(Value::String(s)) => s.clone(),
                Some(other) => other.to_string(),
                None => continue,
            };
            if said == id {
                return Ok(value);
            }
        }
    }

    /// `tools/call`. Blocks until the server answers, which for an ask is when a person has.
    pub fn call(&mut self, tool: &str, arguments: &Value) -> Result<ToolText, String> {
        let id = self.take_id();
        self.send(&json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":tool,"arguments":arguments}}))?;
        let answer = self.hear(&id.to_string())?;
        if let Some(error) = answer.get("error") {
            return Ok(ToolText {
                text: error.to_string(),
                is_error: true,
            });
        }
        let result = answer.get("result").cloned().unwrap_or(Value::Null);
        let text = result
            .get("content")
            .and_then(Value::as_array)
            .map(|parts| {
                parts
                    .iter()
                    .filter_map(|p| p.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("")
            })
            .unwrap_or_default();
        Ok(ToolText {
            text,
            is_error: result
                .get("isError")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        })
    }
}

impl Drop for McpClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
