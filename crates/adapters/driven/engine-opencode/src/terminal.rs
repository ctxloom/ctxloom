//! opencode's terminal, fed by the run's client (R-terminal-client).
//!
//! opencode's TUI serves opencode's HTTP API (verified live on 1.18.4: the
//! same API `opencode serve` has, basic auth, user `opencode`), and a fed
//! message is posted to it as the prompt (`POST /session/<id>/prompt_async`)
//! of the TUI's own session. The 2xx is the acknowledgement.
//!
//! Where, and which session, are the TUI's to say, never guessed: the TUI is
//! launched on `--port 0` under a random password that lives only in its
//! environment, and ctxloom's plugin, which runs inside it, writes the URL
//! its server really serves on and the session it shows into the rendezvous
//! file ([`RENDEZVOUS_VARIABLE`]). The client authenticates only to a
//! loopback URL that file names, so no port is picked for another process to
//! take, and no session is picked from the store another TUI shares.
//!
//! A post that fails BEFORE its request left (no rendezvous, a connection
//! refused) is a failure the client reports and the daemon resends. One that
//! fails AFTER it may have reached the server (a read timeout, a reset, a
//! 5xx) is counted as made, never sent again (rule 6: at most once), and said
//! in a notice ([`agent_feed_port::AgentFeed::unconfirmed`]).

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_feed_port::{AgentFeed, Recorded};
use coded_diagnostic::{code, Arg, Diagnostic};
use file_system::Fs;
use run_ports::Launch;

use crate::child::{password, PASSWORD_VARIABLE};

/// The variable that names the file the plugin writes its TUI's URL and session into.
pub const RENDEZVOUS_VARIABLE: &str = "CTXLOOM_OPENCODE_RENDEZVOUS";

/// The host the TUI's server listens on: this machine only.
const HOST: &str = "127.0.0.1";

/// How long one request may take.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);

/// Why a fed message did not reach opencode's TUI, or may not have. Never the password.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FeedFailure {
    /// The TUI has not said where it serves: its plugin has not written the rendezvous.
    NotReady { path: String },
    /// The rendezvous names a server that is not on this machine: nothing is sent there.
    Foreign { url: String },
    /// The request did not leave: nothing listens there.
    Unreachable { url: String, detail: String },
    /// The server answered with a status that says the message was not taken.
    Refused { url: String, status: u16 },
    /// The server's answer, or the rendezvous, is not one this reads.
    Unreadable { url: String, detail: String },
    /// The request was sent and its end is not known (a timeout, a reset, a server error): it is
    /// counted as made and not sent again.
    Unconfirmed { url: String, detail: String },
}

impl fmt::Display for FeedFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        coded_diagnostic::display(self, f)
    }
}

impl Diagnostic for FeedFailure {
    fn code(&self) -> &str {
        match self {
            FeedFailure::NotReady { .. } => code!("feed-not-ready"),
            FeedFailure::Foreign { .. } => code!("feed-foreign"),
            FeedFailure::Unreachable { .. } => code!("feed-unreachable"),
            FeedFailure::Refused { .. } => code!("feed-refused"),
            FeedFailure::Unreadable { .. } => code!("feed-unreadable"),
            FeedFailure::Unconfirmed { .. } => code!("feed-unconfirmed"),
        }
    }

    fn args(&self) -> Vec<(&str, Arg)> {
        match self {
            FeedFailure::NotReady { path } => vec![("path", path.as_str().into())],
            FeedFailure::Foreign { url } => vec![("url", url.as_str().into())],
            FeedFailure::Unreachable { url, detail }
            | FeedFailure::Unreadable { url, detail }
            | FeedFailure::Unconfirmed { url, detail } => {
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

/// opencode's terminal wake: its TUI's HTTP API, found through the rendezvous.
pub struct TerminalWake {
    fs: Arc<dyn Fs>,
}

impl TerminalWake {
    /// The wake whose rendezvous files are read through `fs`.
    pub fn new(fs: Arc<dyn Fs>) -> TerminalWake {
        TerminalWake { fs }
    }
}

impl run_ports::TerminalWake for TerminalWake {
    /// opencode's session exports no endpoint to bind from afterwards; the
    /// launch names where its plugin will say ([`TerminalWake::prepare`]).
    fn bind(&self, _exported: &dyn Fn(&str) -> Option<String>) -> Option<Arc<dyn AgentFeed>> {
        None
    }

    fn prepare(&self, launch: &mut Launch, rendezvous: &Path) -> Option<Arc<dyn AgentFeed>> {
        if launch.engine != crate::NAME {
            return None;
        }
        let password = password().ok()?;
        // Port 0: opencode takes a free one itself and its plugin says which.
        launch.args.extend([
            "--hostname".to_string(),
            HOST.to_string(),
            "--port".to_string(),
            "0".to_string(),
        ]);
        launch
            .env
            .insert(PASSWORD_VARIABLE.to_string(), password.clone());
        launch.env.insert(
            RENDEZVOUS_VARIABLE.to_string(),
            rendezvous.display().to_string(),
        );
        Some(Arc::new(Poster::new(
            Arc::clone(&self.fs),
            rendezvous.to_path_buf(),
            password,
        )))
    }
}

/// What the plugin wrote: where the TUI's server is, and the session it shows (none before it has one).
#[derive(Debug, serde::Deserialize)]
struct Told {
    url: String,
    session: Option<String>,
}

/// The post of a fed message to one TUI's server.
pub(crate) struct Poster {
    fs: Arc<dyn Fs>,
    rendezvous: PathBuf,
    password: String,
    /// The session this client made for the TUI to show, when the TUI had none to name.
    made: Mutex<Option<String>>,
    /// What was sent and cannot be vouched for, until it is taken.
    unconfirmed: Mutex<Vec<FeedFailure>>,
}

impl fmt::Debug for Poster {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "opencode terminal feed by {}", self.rendezvous.display())
    }
}

/// What a request came to.
enum Sent {
    /// The server took it.
    Taken(String),
    /// It did not leave, or the server said it did not take it.
    Failed(FeedFailure),
    /// It left and its end is not known.
    Unknown(FeedFailure),
}

impl Poster {
    pub(crate) fn new(fs: Arc<dyn Fs>, rendezvous: PathBuf, password: String) -> Poster {
        Poster {
            fs,
            rendezvous,
            password,
            made: Mutex::new(None),
            unconfirmed: Mutex::new(Vec::new()),
        }
    }

    /// Where the TUI says it serves, and its session.
    fn told(&self) -> Result<Told, FeedFailure> {
        let path = self.rendezvous.display().to_string();
        let text = self
            .fs
            .read_to_string(&self.rendezvous)
            .ok()
            .filter(|text| !text.trim().is_empty())
            .ok_or_else(|| FeedFailure::NotReady { path: path.clone() })?;
        let told: Told = serde_json::from_str(&text).map_err(|e| FeedFailure::Unreadable {
            url: path,
            detail: e.to_string(),
        })?;
        if !on_this_machine(&told.url) {
            return Err(FeedFailure::Foreign { url: told.url });
        }
        Ok(told)
    }

    fn request(
        &self,
        client: &reqwest::blocking::Client,
        method: reqwest::Method,
        url: &str,
        body: Option<&serde_json::Value>,
    ) -> Sent {
        let mut request = client
            .request(method, url)
            .basic_auth("opencode", Some(&self.password));
        if let Some(body) = body {
            request = request
                .header("content-type", "application/json")
                .body(body.to_string());
        }
        match request.send() {
            Ok(answer) => {
                let status = answer.status();
                if status.is_success() {
                    return Sent::Taken(answer.text().unwrap_or_default());
                }
                let code = status.as_u16();
                if status.is_server_error() {
                    Sent::Unknown(FeedFailure::Unconfirmed {
                        url: url.to_string(),
                        detail: format!("status {code}"),
                    })
                } else {
                    Sent::Failed(FeedFailure::Refused {
                        url: url.to_string(),
                        status: code,
                    })
                }
            }
            Err(error) if error.is_connect() => Sent::Failed(FeedFailure::Unreachable {
                url: url.to_string(),
                detail: error_text(&error),
            }),
            Err(error) => Sent::Unknown(FeedFailure::Unconfirmed {
                url: url.to_string(),
                detail: error_text(&error),
            }),
        }
    }

    /// A request whose end is not in doubt: its answer, or why it failed.
    fn sure(
        &self,
        client: &reqwest::blocking::Client,
        method: reqwest::Method,
        url: &str,
        body: Option<&serde_json::Value>,
    ) -> Result<String, FeedFailure> {
        match self.request(client, method, url, body) {
            Sent::Taken(text) => Ok(text),
            // Not the prompt: made again by the next post, which is safe.
            Sent::Failed(failure) | Sent::Unknown(failure) => Err(failure),
        }
    }

    /// The session the message is the prompt of: the TUI's own, as its plugin wrote it; where it
    /// has none yet, one made here and shown in the TUI.
    fn session(
        &self,
        client: &reqwest::blocking::Client,
        told: &Told,
    ) -> Result<String, FeedFailure> {
        if let Some(session) = &told.session {
            return Ok(session.clone());
        }
        let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(session) = made.as_ref() {
            return Ok(session.clone());
        }
        let url = format!("{}/session", told.url);
        let answer = self.sure(
            client,
            reqwest::Method::POST,
            &url,
            Some(&serde_json::json!({})),
        )?;
        let id = serde_json::from_str::<serde_json::Value>(&answer)
            .ok()
            .and_then(|v| v["id"].as_str().map(str::to_string))
            .ok_or_else(|| FeedFailure::Unreadable {
                url: url.clone(),
                detail: "no id in the new session".to_string(),
            })?;
        self.sure(
            client,
            reqwest::Method::POST,
            &format!("{}/tui/select-session", told.url),
            Some(&serde_json::json!({ "sessionID": id })),
        )?;
        *made = Some(id.clone());
        Ok(id)
    }

    fn post(&self, line: &str) -> Result<(), FeedFailure> {
        let told = self.told()?;
        let client = reqwest::blocking::Client::builder()
            .use_preconfigured_tls(no_roots())
            // Loopback, never through a proxy the environment names.
            .no_proxy()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|e| FeedFailure::Unreachable {
                url: told.url.clone(),
                detail: error_text(&e),
            })?;
        let id = self.session(&client, &told)?;
        let url = format!("{}/session/{id}/prompt_async", told.url);
        let body = serde_json::json!({ "parts": [{ "type": "text", "text": line }] });
        match self.request(&client, reqwest::Method::POST, &url, Some(&body)) {
            Sent::Taken(_) => Ok(()),
            Sent::Failed(failure) => Err(failure),
            // At most once: counted as made, and said.
            Sent::Unknown(failure) => {
                self.unconfirmed
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(failure);
                Ok(())
            }
        }
    }
}

/// Whether `url` is a plain-HTTP address on this machine: the only place the password goes.
fn on_this_machine(url: &str) -> bool {
    ["http://127.0.0.1:", "http://localhost:", "http://[::1]:"]
        .iter()
        .any(|prefix| url.starts_with(prefix))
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
        // On a thread of its own: the blocking client does not run on the
        // runtime thread that calls this, and what calls this does so on a
        // blocking thread of its own, so the run's lease is not held up.
        std::thread::scope(|scope| scope.spawn(|| self.post(line)).join())
            .map_err(|_| "engine-opencode-feed-panicked".to_string())?
            .map_err(|failure| failure.to_string())
    }

    fn unconfirmed(&self) -> Vec<Box<dyn Diagnostic>> {
        std::mem::take(&mut *self.unconfirmed.lock().unwrap_or_else(|e| e.into_inner()))
            .into_iter()
            .map(|failure| Box::new(failure) as Box<dyn Diagnostic>)
            .collect()
    }
}

#[cfg(test)]
#[path = "terminal.test.rs"]
mod tests;
