//! opencode's terminal, fed by the run's client (R-terminal-client).
//!
//! opencode's TUI serves opencode's HTTP API on the port it is given, under
//! the password in its environment (verified live on 1.18.4: the same API
//! `opencode serve` has, basic auth, user `opencode`). So the TUI is
//! launched on a free local port with a random password that lives only in
//! its environment, and a fed message is posted as the prompt
//! (`POST /session/<id>/prompt_async`) of the session the TUI shows. The
//! 2xx is the acknowledgement; an unreachable or refusing server is a typed
//! failure the client reports.
//!
//! The session: the TUI makes its session at the first prompt, so the target
//! is chosen at each post, never fixed at launch: the newest session of the
//! TUI's directory (it follows the user into a new session), and where there
//! is none yet one is made and the TUI told to show it
//! (`POST /tui/select-session`).
//!
//! The rendezvous the client waits for is made by ctxloom's plugin once the
//! TUI has loaded it ([`RENDEZVOUS_VARIABLE`]); the TUI's server may start a
//! moment later, so the first post waits a bounded time for it.

use std::fmt;
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use agent_feed_port::{AgentFeed, Recorded};
use coded_diagnostic::{code, Arg, Diagnostic};
use run_ports::Launch;

use crate::child::{password, PASSWORD_VARIABLE};

/// The variable that names the file the plugin makes once the TUI has loaded it.
pub const RENDEZVOUS_VARIABLE: &str = "CTXLOOM_OPENCODE_RENDEZVOUS";

/// The host the TUI's server listens on: this machine only.
const HOST: &str = "127.0.0.1";

/// How long a post waits for the TUI's server to come up.
const STARTUP_WAIT: Duration = Duration::from_secs(20);

/// How long one request may take.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// How long between looks for a server that is not up yet.
const LOOK: Duration = Duration::from_millis(100);

/// Why a fed message did not reach opencode's TUI. Never the password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedFailure {
    /// The server did not answer: nothing listens there, or it did not reply in time.
    Unreachable { url: String, detail: String },
    /// The server answered with a failure status (a wrong password is 401).
    Refused { url: String, status: u16 },
    /// The server's answer is not one this reads.
    Unreadable { url: String, detail: String },
}

impl fmt::Display for FeedFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for FeedFailure {
    fn code(&self) -> &str {
        match self {
            FeedFailure::Unreachable { .. } => code!("feed-unreachable"),
            FeedFailure::Refused { .. } => code!("feed-refused"),
            FeedFailure::Unreadable { .. } => code!("feed-unreadable"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            FeedFailure::Unreachable { url, detail } | FeedFailure::Unreadable { url, detail } => {
                vec![
                    ("url", url.as_str().into()),
                    ("detail", detail.as_str().into()),
                ]
            }
            FeedFailure::Refused { url, status } => vec![
                ("url", url.as_str().into()),
                ("status", Arg::Uint(u64::from(*status))),
            ],
        }
    }
}

/// opencode's terminal wake: its TUI's HTTP API, on the port the launch names.
pub struct TerminalWake;

impl run_ports::TerminalWake for TerminalWake {
    /// opencode's session exports no endpoint to bind from afterwards; the
    /// launch names it ([`TerminalWake::prepare`]).
    fn bind(&self, _exported: &dyn Fn(&str) -> Option<String>) -> Option<Arc<dyn AgentFeed>> {
        None
    }

    fn prepare(&self, launch: &mut Launch, rendezvous: &Path) -> Option<Arc<dyn AgentFeed>> {
        if launch.engine != crate::NAME {
            return None;
        }
        let port = free_port()?;
        let password = password().ok()?;
        launch.args.extend([
            "--hostname".to_string(),
            HOST.to_string(),
            "--port".to_string(),
            port.to_string(),
        ]);
        launch
            .env
            .insert(PASSWORD_VARIABLE.to_string(), password.clone());
        launch.env.insert(
            RENDEZVOUS_VARIABLE.to_string(),
            rendezvous.display().to_string(),
        );
        Some(Arc::new(Poster::new(
            format!("http://{HOST}:{port}"),
            password,
            launch.cwd.clone(),
        )))
    }
}

/// A port nothing listens on now: bound and let go, so the TUI can have it.
/// Another process may take it in between, which the TUI then reports by
/// failing to start.
fn free_port() -> Option<u16> {
    let listener = TcpListener::bind((HOST, 0)).ok()?;
    listener.local_addr().ok().map(|at| at.port())
}

/// The post of a fed message to one TUI's server.
pub(crate) struct Poster {
    base: String,
    password: String,
    /// The TUI's directory: its sessions are those of this directory.
    directory: Option<String>,
    wait: Duration,
}

impl fmt::Debug for Poster {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "opencode terminal feed at {}", self.base)
    }
}

impl Poster {
    pub(crate) fn new(base: String, password: String, directory: Option<String>) -> Poster {
        Poster {
            base,
            password,
            directory,
            wait: STARTUP_WAIT,
        }
    }

    /// This, waiting `wait` for the server to come up instead of the usual time.
    #[cfg(test)]
    pub(crate) fn waiting(self, wait: Duration) -> Poster {
        Poster { wait, ..self }
    }

    fn unreachable(&self, error: &reqwest::Error) -> FeedFailure {
        FeedFailure::Unreachable {
            url: self.base.clone(),
            detail: error_text(error),
        }
    }

    fn call(
        &self,
        client: &reqwest::blocking::Client,
        method: reqwest::Method,
        path: &str,
        body: Option<&serde_json::Value>,
    ) -> Result<String, FeedFailure> {
        let deadline = Instant::now() + self.wait;
        loop {
            let mut request = client
                .request(method.clone(), format!("{}{path}", self.base))
                .basic_auth("opencode", Some(&self.password));
            if let Some(body) = body {
                request = request
                    .header("content-type", "application/json")
                    .body(body.to_string());
            }
            match request.send() {
                Ok(answer) => {
                    let status = answer.status();
                    if !status.is_success() {
                        return Err(FeedFailure::Refused {
                            url: format!("{}{path}", self.base),
                            status: status.as_u16(),
                        });
                    }
                    return answer.text().map_err(|e| self.unreachable(&e));
                }
                Err(error) if error.is_connect() && Instant::now() < deadline => {
                    std::thread::sleep(LOOK);
                }
                Err(error) => return Err(self.unreachable(&error)),
            }
        }
    }

    /// The session the message is the prompt of.
    fn session(&self, client: &reqwest::blocking::Client) -> Result<String, FeedFailure> {
        let listed = self.call(client, reqwest::Method::GET, "/session", None)?;
        let unreadable = |detail: String| FeedFailure::Unreadable {
            url: format!("{}/session", self.base),
            detail,
        };
        let sessions: Vec<serde_json::Value> =
            serde_json::from_str(&listed).map_err(|e| unreadable(e.to_string()))?;
        let newest = sessions
            .iter()
            .filter(|s| {
                self.directory
                    .as_deref()
                    .is_none_or(|dir| s["directory"].as_str() == Some(dir))
            })
            .max_by_key(|s| s["time"]["updated"].as_u64().unwrap_or(0))
            .and_then(|s| s["id"].as_str());
        if let Some(id) = newest {
            return Ok(id.to_string());
        }
        let made = self.call(
            client,
            reqwest::Method::POST,
            "/session",
            Some(&serde_json::json!({})),
        )?;
        let made: serde_json::Value =
            serde_json::from_str(&made).map_err(|e| unreadable(e.to_string()))?;
        let id = made["id"]
            .as_str()
            .ok_or_else(|| unreadable("no id in the new session".to_string()))?
            .to_string();
        self.call(
            client,
            reqwest::Method::POST,
            "/tui/select-session",
            Some(&serde_json::json!({ "sessionID": id })),
        )?;
        Ok(id)
    }

    fn post(&self, line: &str) -> Result<(), FeedFailure> {
        let client = reqwest::blocking::Client::builder()
            .use_preconfigured_tls(no_roots())
            // Loopback, never through a proxy the environment names.
            .no_proxy()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|e| FeedFailure::Unreachable {
                url: self.base.clone(),
                detail: error_text(&e),
            })?;
        let id = self.session(&client)?;
        self.call(
            &client,
            reqwest::Method::POST,
            &format!("/session/{id}/prompt_async"),
            Some(&serde_json::json!({ "parts": [{ "type": "text", "text": line }] })),
        )
        .map(drop)
    }
}

/// The TLS config reqwest here must be given though the TUI is plain HTTP: ring, and no roots, so
/// nothing is trusted that was not asked for.
fn no_roots() -> rustls::ClientConfig {
    rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("ring supports the safe default protocol versions")
        .with_root_certificates(rustls::RootCertStore::empty())
        .with_no_client_auth()
}

/// An HTTP failure in words, its causes chained (the URL it names holds no secret).
fn error_text(error: &reqwest::Error) -> String {
    let mut text = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

impl AgentFeed for Poster {
    fn post_wake(&self, _: Recorded, line: &str) -> Result<(), String> {
        // On a thread of its own: the blocking client must not run inside the
        // async runtime that calls this.
        let (base, password, directory, wait) = (
            self.base.clone(),
            self.password.clone(),
            self.directory.clone(),
            self.wait,
        );
        let line = line.to_string();
        std::thread::spawn(move || {
            Poster {
                base,
                password,
                directory,
                wait,
            }
            .post(&line)
        })
        .join()
        .map_err(|_| "engine-opencode-feed-panicked".to_string())?
        .map_err(|failure| failure.to_string())
    }
}

#[cfg(test)]
#[path = "terminal.test.rs"]
mod tests;
