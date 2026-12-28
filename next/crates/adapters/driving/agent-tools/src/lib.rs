//! What the agent runs: `mcp serve` and `hook claude-code execute`, both clients of the door, the
//! agent's gRPC service on its runner (`door-proto`).
//!
//! Both find the door by the file that `DOOR_VARIABLE` names, in which the runner wrote where it is,
//! its certificate and the key of this one run ([`Link`]). The key is never an argument, and it is in
//! no log, error or `Debug` of this crate.
//!
//! - [`run_mcp`] serves ctxloom's tools over stdio ([`tools`] lists them): `child_launch`,
//!   `child_stop`, `child_clear`, `child_close`, `message_send`, `worker_list` and `approval_prompt`, the permission
//!   tool that Claude calls.
//! - [`run_hook`] passes Claude's own JSON to the runner unread and prints the runner's answer as it
//!   came. It never blocks or breaks its agent: when the runner is gone it warns on stderr, prints
//!   nothing and exits 0.
//!
//! A call whose answer is lost is repeated under the call id its client made once for it, within a
//! bound ([`Patience`]), and when the runner is gone for good the error says so ([`ToolsError::RunnerGone`]).

mod catalog;
mod client;
mod error;
mod hook;
mod intercept;
mod link;
mod mcp;

pub use catalog::{calls_of_tools, tools, APPROVAL_PROMPT, TOOL_NAMES, WAYS};
pub use client::{new_call_id, DoorClient, Patience};
pub use error::ToolsError;
pub use hook::{hook, run_hook, HookOutcome, Streams};
pub use link::{Link, DOOR_VARIABLE};
pub use mcp::{run_mcp, serve_over, Server, SERVER_NAME};

/// How a diagnostic is said to the engine or to the person: its words, as the program's catalog
/// renders them.
pub type Say = dyn Fn(&dyn coded_diagnostic::Diagnostic) -> String + Send + Sync;

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    let tool = || "child_launch".to_owned();
    vec![
        Box::new(ToolsError::NoDoor {
            variable: DOOR_VARIABLE.into(),
        }),
        Box::new(ToolsError::DoorUnreadable {
            path: "/run/door".into(),
            ext_err_txt: "no such file".into(),
        }),
        Box::new(ToolsError::DoorMalformed {
            path: "/run/door".into(),
        }),
        Box::new(ToolsError::RunnerGone {
            attempts: 3,
            ext_err_txt: "connection refused".into(),
        }),
        Box::new(ToolsError::KeyRefused),
        Box::new(ToolsError::CallFailed {
            status: "Internal".into(),
            ext_err_txt: "oops".into(),
        }),
        Box::new(ToolsError::EmptyAnswer { call: "c-1".into() }),
        Box::new(ToolsError::UnknownTool {
            tool: "child_wipe".into(),
        }),
        Box::new(ToolsError::ArgumentMissing {
            tool: tool(),
            argument: "role".into(),
        }),
        Box::new(ToolsError::UnknownArgument {
            tool: tool(),
            argument: "prompt".into(),
        }),
        Box::new(ToolsError::ArgumentType {
            tool: tool(),
            argument: "task".into(),
            expected: "string".into(),
        }),
        Box::new(ToolsError::WayInvalid {
            given: "shout".into(),
        }),
        Box::new(ToolsError::Refused {
            why: "quiet-silver-fern is not your child".into(),
            what_to_do: "stop only your own children".into(),
        }),
        Box::new(ToolsError::McpFailed {
            ext_err_txt: "the transport closed".into(),
        }),
    ]
}

#[cfg(test)]
mod fake;
#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
