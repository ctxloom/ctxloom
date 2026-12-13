//! opencode's terminal: the TUI is launched on a local port under a password, and a fed message is
//! posted to its server as the prompt of the session it shows.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use agent_feed_port::{AgentFeed, Gate, Recorded};
use run_ports::TerminalWake as _;

use crate::terminal::{Poster, PASSWORD_VARIABLE, RENDEZVOUS_VARIABLE};

const LINE: &str = "ctxloom: message from the owner 0123456789abcdef";

fn terminal_launch(engine: &str) -> run_ports::Launch {
    run_ports::Launch::new(
        run_ports::LaunchKind::Terminal,
        engine,
        run_ports::Stdio::Inherit,
        run_ports::TurnCommand::new("opencode"),
    )
}

fn recorded() -> Recorded {
    Recorded::applied(Gate::WakeIssued, true).expect("a recorded wake")
}

/// One request the stub saw.
#[derive(Clone, Debug)]
struct Seen {
    method: String,
    path: String,
    authorization: String,
    body: String,
}

/// The value of header `name` in a raw request, whatever its case.
fn header(raw: &str, name: &str) -> Option<String> {
    raw.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name)
            .then(|| value.trim().to_string())
    })
}

/// A stub opencode server: answers each request by `answer`, and keeps what it saw.
struct Stub {
    port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Stub {
    fn serving(answer: impl Fn(&Seen) -> (u16, String) + Send + 'static) -> Stub {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let mut raw = Vec::new();
                let mut chunk = [0u8; 4096];
                let (head_end, length) = loop {
                    let Ok(n) = stream.read(&mut chunk) else {
                        break (0, 0);
                    };
                    if n == 0 {
                        break (0, 0);
                    }
                    raw.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&raw).to_string();
                    if let Some(end) = text.find("\r\n\r\n") {
                        let length = text
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                            })
                            .unwrap_or(0);
                        if raw.len() >= end + 4 + length {
                            break (end + 4, length);
                        }
                    }
                };
                let text = String::from_utf8_lossy(&raw).to_string();
                let mut lines = text.lines();
                let first = lines.next().unwrap_or_default().to_string();
                let mut parts = first.split(' ');
                let (method, path) = (
                    parts.next().unwrap_or_default().to_string(),
                    parts.next().unwrap_or_default().to_string(),
                );
                let authorization = text
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("authorization:")
                            .map(|_| l[14..].trim().to_string())
                    })
                    .unwrap_or_default();
                let body = String::from_utf8_lossy(
                    &raw[head_end..head_end + length.min(raw.len() - head_end)],
                )
                .to_string();
                let request = Seen {
                    method,
                    path,
                    authorization,
                    body,
                };
                let (status, reply) = answer(&request);
                kept.lock().unwrap().push(request);
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                    reply.len()
                );
            }
        });
        Stub { port, seen }
    }

    fn requests(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

const PASSWORD: &str = "pw-for-the-stub";

fn basic(password: &str) -> String {
    use base64::Engine as _;
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("opencode:{password}"))
    )
}

/// A stub that is opencode's for the sessions it lists: `sessions` is the JSON array
/// `GET /session` answers, and each other route answers 200 as long as the password is right.
fn opencode_with(sessions: &'static str) -> Stub {
    Stub::serving(move |request| {
        if request.authorization != basic(PASSWORD) {
            return (401, String::new());
        }
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/session") => (200, sessions.to_string()),
            ("POST", "/session") => (
                200,
                r#"{"id":"ses_made","directory":"/work/demo"}"#.to_string(),
            ),
            _ => (200, "true".to_string()),
        }
    })
}

fn poster(port: u16, password: &str, directory: Option<&str>) -> Poster {
    Poster::new(
        format!("http://127.0.0.1:{port}"),
        password.to_string(),
        directory.map(str::to_string),
    )
    .waiting(Duration::from_millis(600))
}

const SESSIONS: &str = r#"[
  {"id":"ses_other_dir","directory":"/elsewhere","time":{"created":1,"updated":900}},
  {"id":"ses_old","directory":"/work/demo","time":{"created":1,"updated":10}},
  {"id":"ses_new","directory":"/work/demo","time":{"created":2,"updated":50}}
]"#;

/// The TUI is claimed on a local port: `--hostname 127.0.0.1 --port N`, the password only in its
/// environment (never in a flag), and the rendezvous named for the plugin to make.
#[test]
fn an_opencode_terminal_is_launched_on_a_local_port_under_a_password() {
    let mut launch = terminal_launch(crate::NAME);
    let feed = crate::TerminalWake.prepare(&mut launch, std::path::Path::new("/tmp/r.ready"));
    assert!(feed.is_some());
    let at = launch
        .args
        .iter()
        .position(|a| a == "--port")
        .expect("a port flag");
    let port: u16 = launch.args[at + 1].parse().expect("a port number");
    assert!(port > 0);
    let host = launch
        .args
        .iter()
        .position(|a| a == "--hostname")
        .expect("a host flag");
    assert_eq!(launch.args[host + 1], "127.0.0.1");
    let password = launch
        .env
        .get(PASSWORD_VARIABLE)
        .expect("the password in the environment");
    assert_eq!(password.len(), 64, "256 random bits as hex");
    assert!(
        !launch.args.iter().any(|a| a.contains(password.as_str())),
        "the password is never in argv"
    );
    assert_eq!(
        launch.env.get(RENDEZVOUS_VARIABLE).map(String::as_str),
        Some("/tmp/r.ready")
    );
}

/// Two launches get two passwords.
#[test]
fn each_launch_gets_its_own_password() {
    let mut a = terminal_launch(crate::NAME);
    let mut b = terminal_launch(crate::NAME);
    crate::TerminalWake.prepare(&mut a, std::path::Path::new("/tmp/a"));
    crate::TerminalWake.prepare(&mut b, std::path::Path::new("/tmp/b"));
    assert_ne!(a.env[PASSWORD_VARIABLE], b.env[PASSWORD_VARIABLE]);
}

/// Another engine's terminal is not opencode's to claim, and its launch is left as it was.
#[test]
fn opencode_leaves_another_engines_terminal_alone() {
    let mut launch = terminal_launch("claude-code");
    assert!(crate::TerminalWake
        .prepare(&mut launch, std::path::Path::new("/tmp/r.ready"))
        .is_none());
    assert!(launch.args.is_empty() && launch.env.is_empty());
}

/// A fed message is posted as the prompt of the NEWEST session in the TUI's directory, with the
/// password as basic auth, its framed text whole.
#[test]
fn a_fed_message_is_posted_as_the_prompt_of_the_newest_session_in_the_directory() {
    let stub = opencode_with(SESSIONS);
    poster(stub.port, PASSWORD, Some("/work/demo"))
        .post_wake(recorded(), LINE)
        .expect("posted");
    let seen = stub.requests();
    let post = seen.last().expect("a request");
    assert_eq!(
        (post.method.as_str(), post.path.as_str()),
        ("POST", "/session/ses_new/prompt_async")
    );
    assert_eq!(post.authorization, basic(PASSWORD));
    let body: serde_json::Value = serde_json::from_str(&post.body).expect("json");
    assert_eq!(body["parts"][0]["type"], "text");
    assert_eq!(body["parts"][0]["text"], LINE);
    assert!(body.get("noReply").is_none(), "a prompt starts a turn");
}

/// Each fed message is one post: two messages, two prompts, nothing batched or repeated.
#[test]
fn each_fed_message_is_one_prompt() {
    let stub = opencode_with(SESSIONS);
    let poster = poster(stub.port, PASSWORD, Some("/work/demo"));
    poster.post_wake(recorded(), "first").unwrap();
    poster.post_wake(recorded(), "second").unwrap();
    let prompts: Vec<String> = stub
        .requests()
        .into_iter()
        .filter(|r| r.path.ends_with("/prompt_async"))
        .map(|r| {
            serde_json::from_str::<serde_json::Value>(&r.body).unwrap()["parts"][0]["text"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(prompts, ["first", "second"]);
}

/// With no session in the directory yet (the TUI makes one at its first prompt), one is made and
/// the TUI is told to show it, then the message is posted to it.
#[test]
fn with_no_session_yet_one_is_made_and_selected_before_the_post() {
    let stub = opencode_with("[]");
    poster(stub.port, PASSWORD, Some("/work/demo"))
        .post_wake(recorded(), LINE)
        .expect("posted");
    let routes: Vec<String> = stub
        .requests()
        .iter()
        .map(|r| format!("{} {}", r.method, r.path))
        .collect();
    assert_eq!(
        routes,
        [
            "GET /session",
            "POST /session",
            "POST /tui/select-session",
            "POST /session/ses_made/prompt_async"
        ]
    );
    let select = &stub.requests()[2];
    assert!(select.body.contains("ses_made"), "{}", select.body);
}

/// A wrong password is refused by the server and said so, with a stable code and never the password.
#[test]
fn a_refused_post_is_a_typed_failure_that_never_shows_the_password() {
    let stub = opencode_with(SESSIONS);
    let failed = poster(stub.port, "the-wrong-password", Some("/work/demo"))
        .post_wake(recorded(), LINE)
        .expect_err("refused");
    assert!(failed.contains("engine-opencode-feed-refused"), "{failed}");
    assert!(failed.contains("401"), "{failed}");
    assert!(!failed.contains("the-wrong-password"), "{failed}");
}

/// A prompt the server answers with an error is a failure, not an acknowledgement.
#[test]
fn a_prompt_the_server_rejects_is_a_failure() {
    let stub = Stub::serving(|request| {
        if request.path.ends_with("/prompt_async") {
            (500, "boom".to_string())
        } else if request.method == "GET" {
            (200, SESSIONS.to_string())
        } else {
            (200, "true".to_string())
        }
    });
    let failed = poster(stub.port, PASSWORD, Some("/work/demo"))
        .post_wake(recorded(), LINE)
        .expect_err("rejected");
    assert!(
        failed.contains("engine-opencode-feed-refused") && failed.contains("500"),
        "{failed}"
    );
}

/// A server nobody listens on is a typed failure naming where, after the bounded wait for the TUI
/// to come up, and never a silent drop.
#[test]
fn an_unreachable_server_is_a_typed_failure_saying_where() {
    let closed = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let started = std::time::Instant::now();
    let failed = poster(closed, PASSWORD, None)
        .post_wake(recorded(), LINE)
        .expect_err("unreachable");
    assert!(
        failed.contains("engine-opencode-feed-unreachable"),
        "{failed}"
    );
    assert!(failed.contains(&closed.to_string()), "{failed}");
    assert!(
        started.elapsed() >= Duration::from_millis(500),
        "it waited for the TUI to come up"
    );
}

/// A server that comes up after the first message is posted to once it is there: the wait is for
/// the TUI's start, not a drop.
#[test]
fn a_server_that_is_a_moment_late_still_gets_the_message() {
    let port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let late = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(250));
        let listener = TcpListener::bind(("127.0.0.1", port)).expect("the same port");
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 8192];
        let n = stream.read(&mut buf).unwrap();
        let first = String::from_utf8_lossy(&buf[..n])
            .lines()
            .next()
            .unwrap_or_default()
            .to_string();
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]"
        );
        first
    });
    let _ = poster(port, PASSWORD, None).post_wake(recorded(), LINE);
    assert!(
        late.join().unwrap().starts_with("GET /session"),
        "it reached the late server"
    );
}

/// The password is in no Debug output of the poster.
#[test]
fn the_poster_never_shows_its_password() {
    let shown = format!("{:?}", poster(1, "secret-password-value", None));
    assert!(!shown.contains("secret-password-value"), "{shown}");
}
