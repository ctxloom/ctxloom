//! claude's cross-session messaging socket, as the run's terminal client posts
//! a fed message to it. claude listens on a socket and exports where
//! (`CLAUDE_CODE_MESSAGING_SOCKET`), and a token (`..._TOKEN`), to every
//! process it starts. A post there is
//! NDJSON: an auth line when there is a token, then a user line, which
//! starts a turn in an idle TUI; in a busy one its top-level `priority`
//! places it (`later`, `next`, `now`: [`priority`]).
//! The wire is undocumented: `just validate-wake-claude` measures it on each
//! claude bump (2.1.325, Linux: the wire as Go ctxloom read it; a post from
//! a process that is not claude's descendant is not refused, "auth line
//! optional here" in claude's own log).
//!
//! The token never leaves this value: never in a `Debug`, a failure or a log.
//! The post is the platform's (`os::socket::post_local`): a unix socket;
//! on Windows, whose endpoint is not measured, a post fails, said.

use std::fmt;
use std::io;
use std::sync::Arc;

use agent_feed_port::AgentFeed;
use agent_feed_port::{MessageDelivery, Recorded};
use coded_diagnostic::{code, Arg, Diagnostic};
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
    /// Posts that may have reached claude and then failed, each said once.
    unconfirmed: std::sync::Mutex<Vec<io::Error>>,
}

impl fmt::Debug for MessagingWake {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "claude messaging wake at {}", self.socket)
    }
}

/// The socket claude's launch names (`exported` reads a variable); none where
/// it names none.
fn messaging_wake(exported: &dyn Fn(&str) -> Option<String>) -> Option<MessagingWake> {
    let socket = exported(SOCKET_VARIABLE).filter(|socket| !socket.is_empty())?;
    Some(MessagingWake {
        socket,
        token: exported(TOKEN_VARIABLE).unwrap_or_default(),
        unconfirmed: std::sync::Mutex::new(Vec::new()),
    })
}

/// The flag that names the socket claude listens for messages on.
const SOCKET_FLAG: &str = "--messaging-socket-path";

/// claude's terminal feed: its messaging socket, named by the launch.
pub struct TerminalWake;

impl engine_ports::TerminalWake for TerminalWake {
    /// Wake, steer and urgent, each a priority of its own on the socket
    /// ([`priority`]); no interrupt, because nothing cancels a running tool.
    fn deliveries(&self) -> &'static [MessageDelivery] {
        &[
            MessageDelivery::Wake,
            MessageDelivery::Steer,
            MessageDelivery::Urgent,
        ]
    }

    /// claude's TUI listens on the socket its `--messaging-socket-path` names;
    /// a fed message is a user line posted there.
    fn prepare(
        &self,
        launch: &mut engine_ports::Launch,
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

/// claude's priority for a delivery posted to its messaging socket, a
/// top-level field of the user line (measured on claude 2.1.349; one inside
/// `message` is ignored). wake waits for the turn in flight to end; steer is
/// read inside it, after the running tool; urgent ends the turn at that tool
/// and runs the message as the next. Nothing cancels a running tool, so a
/// terminal offers no interrupt ([`TerminalWake::deliveries`]) and one is
/// lowered to urgent before it is posted: it carries urgent's priority.
fn priority(delivery: MessageDelivery) -> &'static str {
    match delivery {
        MessageDelivery::Wake => "later",
        MessageDelivery::Steer => "next",
        MessageDelivery::Urgent | MessageDelivery::Interrupt => "now",
    }
}

/// The post of `line` as `delivery`: the auth line with `token` (none when it
/// is empty), then the user line carrying the delivery's [`priority`], each a
/// JSON object on a line of its own.
pub fn wire(token: &str, line: &str, delivery: MessageDelivery) -> String {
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
        ("priority", Json::text(priority(delivery))),
    ]));
    lines
        .iter()
        .map(|doc| crate::codec::compact(doc) + "\n")
        .collect()
}

impl MessagingWake {
    /// What became of a post: `Ok` when it was taken, and when it may have been (a write that began
    /// and then failed or timed out: counted as made and said, never posted again, rule 6); an
    /// `Err`, a refusal the daemon owes again, only when nothing was written (no socket, nobody
    /// listening).
    fn settle(&self, posted: io::Result<()>) -> Result<(), String> {
        match posted {
            Ok(()) => Ok(()),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) =>
            {
                Err(format!("claude's messaging socket {}: {e}", self.socket))
            }
            Err(e) => {
                self.unconfirmed
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(e);
                Ok(())
            }
        }
    }
}

impl AgentFeed for MessagingWake {
    fn post_wake(&self, _: Recorded, delivery: MessageDelivery, line: &str) -> Result<(), String> {
        let socket = std::path::Path::new(&self.socket);
        self.settle(os::socket::post_local(
            socket,
            wire(&self.token, line, delivery).as_bytes(),
            WRITE_TIMEOUT,
        ))
    }

    fn unconfirmed(&self) -> Vec<Box<dyn Diagnostic>> {
        std::mem::take(&mut *self.unconfirmed.lock().unwrap_or_else(|e| e.into_inner()))
            .into_iter()
            .map(|e| {
                Box::new(WakeUnconfirmed {
                    socket: self.socket.clone(),
                    detail: e.to_string(),
                }) as Box<dyn Diagnostic>
            })
            .collect()
    }
}

/// A post to claude's socket that began and whose end is not known: counted as made.
#[derive(Debug)]
struct WakeUnconfirmed {
    socket: String,
    detail: String,
}

impl fmt::Display for WakeUnconfirmed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for WakeUnconfirmed {
    fn code(&self) -> &str {
        code!("feed-unconfirmed")
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        vec![
            ("socket", self.socket.as_str().into()),
            ("detail", self.detail.as_str().into()),
        ]
    }
}

#[cfg(test)]
#[path = "messaging.test.rs"]
mod tests;
