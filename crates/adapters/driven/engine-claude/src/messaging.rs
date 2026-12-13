//! claude's cross-session messaging socket, as the terminal wake posts to it
//! (owner ruling 2026-11-18). claude listens on a socket and exports where
//! (`CLAUDE_CODE_MESSAGING_SOCKET`), and a token (`..._TOKEN`), to every
//! process it starts, ctxloom's own MCP server among them. A post there is
//! NDJSON: an auth line when there is a token, then a user line, which
//! starts a turn in an idle TUI (queued as the next prompt in a busy one).
//! The wire is undocumented: `just validate-wake-claude` measures it on each
//! claude bump (2.1.325, Linux: the wire as Go ctxloom read it; a post from
//! a process that is not claude's descendant is not refused, "auth line
//! optional here" in claude's own log).
//!
//! The token never leaves this value: never in a `Debug`, a failure or a log.
//! The post is the platform's (`os::socket::post_local`): a unix socket;
//! on Windows, whose endpoint is not measured, a post fails, said.

use std::fmt;
use std::sync::Arc;

use agent_feed_port::AgentFeed;
use agent_feed_port::Recorded;
use surface_ports::Json;

/// Where claude says its messaging socket is.
pub const SOCKET_VARIABLE: &str = "CLAUDE_CODE_MESSAGING_SOCKET";

/// The token claude admits a sender by, when it exports one.
pub const TOKEN_VARIABLE: &str = "CLAUDE_CODE_MESSAGING_TOKEN";

/// How long one write of a post may wait on claude reading it.
const WRITE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// One session's messaging socket, bound from what claude exported.
struct MessagingWake {
    socket: String,
    token: String,
}

impl fmt::Debug for MessagingWake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "claude messaging wake at {}", self.socket)
    }
}

/// The wake claude exported to this process (`exported` reads a variable);
/// none where it exported no socket.
fn messaging_wake(exported: &dyn Fn(&str) -> Option<String>) -> Option<MessagingWake> {
    let socket = exported(SOCKET_VARIABLE).filter(|socket| !socket.is_empty())?;
    Some(MessagingWake {
        socket,
        token: exported(TOKEN_VARIABLE).unwrap_or_default(),
    })
}

/// The flag that names the socket claude listens for messages on.
const SOCKET_FLAG: &str = "--messaging-socket-path";

/// claude's terminal wake: its messaging socket, where it exported one.
pub struct TerminalWake;

impl run_ports::TerminalWake for TerminalWake {
    fn bind(&self, exported: &dyn Fn(&str) -> Option<String>) -> Option<Arc<dyn AgentFeed>> {
        messaging_wake(exported).map(|wake| Arc::new(wake) as Arc<dyn AgentFeed>)
    }

    /// claude's TUI listens on the socket its `--messaging-socket-path` names;
    /// a fed message is a user line posted there.
    fn prepare(
        &self,
        launch: &mut run_ports::Launch,
        rendezvous: &std::path::Path,
    ) -> Option<Arc<dyn AgentFeed>> {
        if launch.engine != crate::NAME {
            return None;
        }
        let socket = rendezvous.display().to_string();
        let wake = messaging_wake(&|name| (name == SOCKET_VARIABLE).then(|| socket.clone()))?;
        launch.args.push(SOCKET_FLAG.to_string());
        launch.args.push(socket);
        Some(Arc::new(wake) as Arc<dyn AgentFeed>)
    }
}

/// The post of `line`: the auth line with `token` (none when it is empty),
/// then the user line, each a JSON object on a line of its own.
pub fn wire(token: &str, line: &str) -> String {
    let mut lines = Vec::new();
    if !token.is_empty() {
        lines.push(Json::object([
            ("type", Json::text("auth")),
            ("token", Json::text(token)),
        ]));
    }
    lines.push(Json::object([
        ("type", Json::text("user")),
        (
            "message",
            Json::object([("role", Json::text("user")), ("content", Json::text(line))]),
        ),
    ]));
    lines
        .iter()
        .map(|doc| crate::codec::compact(doc) + "\n")
        .collect()
}

impl AgentFeed for MessagingWake {
    fn post_wake(&self, _: Recorded, line: &str) -> Result<(), String> {
        let socket = std::path::Path::new(&self.socket);
        os::socket::post_local(socket, wire(&self.token, line).as_bytes(), WRITE_TIMEOUT)
            .map_err(|e| format!("claude's messaging socket {}: {e}", self.socket))
    }
}

#[cfg(test)]
#[path = "messaging.test.rs"]
mod tests;
