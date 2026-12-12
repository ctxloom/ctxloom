//! The terminal wake (owner ruling 2026-11-18): what a primary terminal
//! session's ctxloom MCP server posts on its engine's messaging socket to
//! start a turn in an idle TUI, and how the turn's prompt hook knows the
//! prompt was one. The line is a pure trigger carrying a nonce, never a
//! message: the hook delivers the session's pending messages.

use std::sync::Arc;

use agent_feed_port::AgentFeed;

/// An engine's way to wake its idle terminal session: what it exported to
/// the ctxloom MCP server its session started (`exported` reads a variable
/// of that server's environment), bound into the poster the wake's line goes
/// to. An engine with no such way binds none.
pub trait TerminalWake: Send + Sync {
    fn bind(&self, exported: &dyn Fn(&str) -> Option<String>) -> Option<Arc<dyn AgentFeed>>;
}

/// The poster of the first of `engines` that binds one for what was
/// `exported`; none when no engine's session exported a way.
pub fn wake_of(
    engines: &[&dyn TerminalWake],
    exported: &dyn Fn(&str) -> Option<String>,
) -> Option<Arc<dyn AgentFeed>> {
    engines.iter().find_map(|engine| engine.bind(exported))
}

/// Set in the environment of a terminal session whose run has a client
/// attached to the daemon, which feeds it what its messages owe it: its MCP
/// server posts no wake of its own then, or each message would start two
/// turns. Not a secret.
pub const RUN_CLIENT_VARIABLE: &str = "CTXLOOM_RUN_CLIENT";

/// What a wake line starts with.
const PREFIX: &str = "ctxloom: wake ";

/// How many hex digits a nonce is.
pub const NONCE_DIGITS: usize = 16;

/// The prompt a wake with `nonce` starts its turn with: as short as a
/// recognisable trigger can be. What a woken turn is for is the server's
/// instructions' to say, once a session, and its hook's context carries the
/// messages.
pub fn wake_line(nonce: &str) -> String {
    format!("{PREFIX}{nonce}")
}

/// The nonce, when `prompt` IS a wake line (the whole prompt, a trailing
/// newline aside); none for any other prompt, a human's that quotes one
/// among them.
pub fn wake_nonce(prompt: &str) -> Option<&str> {
    let nonce = prompt
        .strip_suffix('\n')
        .unwrap_or(prompt)
        .strip_prefix(PREFIX)?;
    let shaped = nonce.len() == NONCE_DIGITS
        && nonce
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    shaped.then_some(nonce)
}

#[cfg(test)]
#[path = "wake.test.rs"]
mod tests;
