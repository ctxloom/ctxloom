//! The stand-in for the model that ctxloom asks for itself (a title): `claude -p ... --output-format stream-json` with the request on
//! standard input and no `--input-format`. It is the agent named `title` of the test home.
//!
//! It says what it was started with (`question` event: whether any tool, server, hook, session or prompt was given, whether a login
//! came, and the request), and a question that was given a tool is answered with an error, so that a test that holds a title's call
//! to have no tools turns red when it has one. Its config: `answers` (one for each call, in order; none left: `re: ` and the first
//! line of the text to be titled) and `limit_until` (seconds of ctxloom's clock: before it, the provider's usage limit is reached).

use std::io::{Read as _, Write as _};
use std::path::Path;

use serde_json::{json, Value};

use super::AgentDir;

/// The id of the stand-in model of a test home.
pub const ID: &str = "title";

/// The flags that give a program of Claude a tool, a server, a hook, a prompt that is answered, or a conversation that goes on.
const GIVING: [&str; 7] = [
    "--allowedTools",
    "--permission-prompt-tool",
    "--dangerously-skip-permissions",
    "--resume",
    "--continue",
    "--session-id",
    "--append-system-prompt-file",
];

fn after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

/// What in the arguments gives the program more than a question has: each as a short word.
pub fn given(args: &[String]) -> Vec<String> {
    let mut gave: Vec<String> = GIVING
        .iter()
        .filter(|flag| args.iter().any(|a| a == *flag))
        .map(|f| (*f).to_owned())
        .collect();
    if after(args, "--tools") != Some("") {
        gave.push("tools".to_owned());
    }
    let servers = after(args, "--mcp-config")
        .and_then(|c| serde_json::from_str::<Value>(c).ok())
        .and_then(|v| v.get("mcpServers").cloned());
    if !servers.is_some_and(|s| s.as_object().is_some_and(serde_json::Map::is_empty)) {
        gave.push("mcp-servers".to_owned());
    }
    if !args.iter().any(|a| a == "--strict-mcp-config") {
        gave.push("other-mcp-servers".to_owned());
    }
    if !args.iter().any(|a| a == "--no-session-persistence") {
        gave.push("session-on-disk".to_owned());
    }
    let hooks = after(args, "--settings")
        .and_then(|s| serde_json::from_str::<Value>(s).ok())
        .and_then(|v| v.get("hooks").cloned());
    if !hooks.is_some_and(|h| h.as_object().is_some_and(serde_json::Map::is_empty)) {
        gave.push("hooks".to_owned());
    }
    gave
}

/// Whether a request is of a question: print mode, a stream of JSON as the answer, no stream of JSON as the input.
pub fn is_question(args: &[String]) -> bool {
    args.iter().any(|a| a == "-p")
        && after(args, "--output-format") == Some("stream-json")
        && after(args, "--input-format").is_none()
}

fn said(line: &Value) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// The first line of what is to be titled, between the tags of the request.
fn first_line_of(request: &str) -> String {
    request
        .split("<text>")
        .nth(1)
        .and_then(|t| t.split("</text>").next())
        .and_then(|t| t.lines().map(str::trim).find(|l| !l.is_empty()))
        .unwrap_or_default()
        .to_owned()
}

/// The program: 0 when it answered, whatever the answer was.
pub fn main(args: &[String], test_home: &Path, env: &dyn Fn(&str) -> Option<String>) -> i32 {
    let dir = AgentDir::of(test_home, ID);
    let _ = dir.create();
    let mut request = String::new();
    let _ = std::io::stdin().read_to_string(&mut request);
    let gave = given(args);
    let calls = dir
        .events()
        .iter()
        .filter(|e| e["ev"] == "question")
        .count();
    dir.event(
        std::process::id(),
        json!({
            "ev": "question",
            "gave": gave,
            "request": request,
            "args": args,
            "login": env("CLAUDE_CODE_OAUTH_TOKEN").is_some_and(|t| !t.is_empty()),
        }),
    );
    let config: Value = std::fs::read_to_string(dir.config_path())
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or(Value::Null);
    said(&json!({"type": "system", "subtype": "init"}));
    if !gave.is_empty() {
        said(
            &json!({"type": "result", "subtype": "error", "is_error": true,
                     "result": format!("the question was given {}", gave.join(", "))}),
        );
        return 0;
    }
    let now = {
        use worker_ports::Clock as _;
        worker_test_support::SharedClock::open(test_home)
            .map_or(0, |c| c.now().since_epoch().as_secs())
    };
    if let Some(until) = config["limit_until"].as_u64().filter(|until| now < *until) {
        said(&json!({"type": "rate_limit_event",
                     "rate_limit_info": {"status": "rejected", "resetsAt": until}}));
        said(
            &json!({"type": "result", "subtype": "error", "is_error": true,
                     "api_error_status": 429, "result": "usage limit reached"}),
        );
        return 0;
    }
    let answer = config["answers"]
        .as_array()
        .and_then(|a| a.get(calls))
        .and_then(Value::as_str)
        .map_or_else(|| format!("re: {}", first_line_of(&request)), str::to_owned);
    said(&json!({"type": "result", "subtype": "success", "is_error": false, "result": answer}));
    0
}

#[cfg(test)]
#[path = "question.test.rs"]
mod tests;
