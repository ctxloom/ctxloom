//! opencode's terminal: the TUI is launched on a local port under a password, and a fed message is
//! posted to its server as the prompt of the session it shows.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use agent_feed_port::{AgentFeed, Gate, MessageDelivery, Recorded};
use run_ports::TerminalWake as _;

use crate::terminal::{Poster, PASSWORD_VARIABLE, RENDEZVOUS_VARIABLE};
use file_system::{Fs as _, Rooted};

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
    Recorded::applied(Gate::TurnQueued, true).expect("a recorded wake")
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

/// Reads one request off the stream: its head and as much body as its content-length says.
fn read_request(stream: &mut std::net::TcpStream) -> Option<Seen> {
    let mut raw = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = stream.read(&mut chunk).ok().filter(|n| *n > 0)?;
        raw.extend_from_slice(&chunk[..n]);
        let text = String::from_utf8_lossy(&raw).to_string();
        let Some(end) = text.find("\r\n\r\n") else {
            continue;
        };
        let length = header(&text, "content-length")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0);
        if raw.len() >= end + 4 + length {
            return Some(parsed(&text, end + 4, length));
        }
    }
}

/// A raw request as what the stub keeps of it.
fn parsed(text: &str, head_end: usize, length: usize) -> Seen {
    let first = text.lines().next().unwrap_or_default();
    let mut parts = first.split(' ');
    Seen {
        method: parts.next().unwrap_or_default().to_string(),
        path: parts.next().unwrap_or_default().to_string(),
        authorization: header(text, "authorization").unwrap_or_default(),
        body: text[head_end..(head_end + length).min(text.len())].to_string(),
    }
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
                let Some(request) = read_request(&mut stream) else {
                    continue;
                };
                let (status, reply) = answer(&request);
                kept.lock().unwrap().push(request);
                if status == 0 {
                    // The connection ends with no answer: the request left and its end is unknown.
                    continue;
                }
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

/// A stub that is opencode's: every route answers 200 as long as the password is right.
fn opencode() -> Stub {
    Stub::serving(move |request| {
        if request.authorization != basic(PASSWORD) {
            return (401, String::new());
        }
        match (request.method.as_str(), request.path.as_str()) {
            ("POST", "/session") => (200, r#"{"id":"ses_made"}"#.to_string()),
            _ => (200, "true".to_string()),
        }
    })
}

const RENDEZVOUS: &str = "/ready/r.json";

/// A filesystem that holds the rendezvous a plugin would write, naming `url` and `session`.
fn told(url: &str, session: Option<&str>) -> Arc<Rooted> {
    let fs = Arc::new(Rooted::temp().unwrap());
    write_rendezvous(&fs, url, session);
    fs
}

fn write_rendezvous(fs: &Rooted, url: &str, session: Option<&str>) {
    let at = os::fixture(RENDEZVOUS);
    fs.create_dir_all(at.parent().unwrap(), os::Mode::DIR)
        .unwrap();
    let text = serde_json::json!({ "url": url, "session": session }).to_string();
    fs.write_atomic(
        &at,
        text.as_bytes(),
        file_system::Perms::Exact(os::Mode::from_bits(0o644)),
    )
    .unwrap();
}

fn poster_on(fs: &Arc<Rooted>, password: &str) -> Poster {
    Poster::new(fs.clone(), os::fixture(RENDEZVOUS), password.to_string())
}

fn url(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

fn wake() -> crate::TerminalWake {
    crate::TerminalWake::new(Arc::new(Rooted::temp().unwrap()))
}

/// The TUI is launched asking for port 0 (it takes a free one and its plugin says which), the
/// password only in its environment (never in a flag), and the rendezvous named for the plugin.
#[test]
fn an_opencode_terminal_is_launched_on_port_zero_under_a_password() {
    let mut launch = terminal_launch(crate::NAME);
    let feed = wake().prepare(&mut launch, std::path::Path::new("/tmp/r.json"));
    assert!(feed.is_some());
    let at = launch
        .args
        .iter()
        .position(|a| a == "--port")
        .expect("a port flag");
    assert_eq!(
        launch.args[at + 1],
        "0",
        "no port is picked for another process to take"
    );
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
        Some("/tmp/r.json")
    );
}

/// Two launches get two passwords.
#[test]
fn each_launch_gets_its_own_password() {
    let mut a = terminal_launch(crate::NAME);
    let mut b = terminal_launch(crate::NAME);
    wake().prepare(&mut a, std::path::Path::new("/tmp/a"));
    wake().prepare(&mut b, std::path::Path::new("/tmp/b"));
    assert_ne!(a.env[PASSWORD_VARIABLE], b.env[PASSWORD_VARIABLE]);
}

/// Another engine's terminal is not opencode's to claim, and its launch is left as it was.
#[test]
fn opencode_leaves_another_engines_terminal_alone() {
    let mut launch = terminal_launch("claude-code");
    assert!(wake()
        .prepare(&mut launch, std::path::Path::new("/tmp/r.json"))
        .is_none());
    assert!(launch.args.is_empty() && launch.env.is_empty());
}

/// A fed message is posted as the prompt of the session the TUI's plugin named, with the password
/// as basic auth, its text whole, and the session list is never asked: another TUI's newer session
/// in the same directory is not the target.
#[test]
fn a_fed_message_is_posted_to_the_session_the_tui_named_and_no_list_is_asked() {
    let stub = opencode();
    let fs = told(&url(stub.port), Some("ses_mine"));
    poster_on(&fs, PASSWORD)
        .post_wake(recorded(), MessageDelivery::Wake, LINE)
        .expect("posted");
    let seen = stub.requests();
    assert_eq!(seen.len(), 1, "{seen:?}");
    let post = &seen[0];
    assert_eq!(
        (post.method.as_str(), post.path.as_str()),
        ("POST", "/session/ses_mine/prompt_async")
    );
    assert_eq!(post.authorization, basic(PASSWORD));
    let body: serde_json::Value = serde_json::from_str(&post.body).expect("json");
    assert_eq!(body["parts"][0]["type"], "text");
    assert_eq!(body["parts"][0]["text"], LINE);
    assert!(body.get("noReply").is_none(), "a prompt starts a turn");
}

/// Each fed message is one prompt: two messages, two posts, nothing batched or repeated.
#[test]
fn each_fed_message_is_one_prompt() {
    let stub = opencode();
    let fs = told(&url(stub.port), Some("ses_mine"));
    let poster = poster_on(&fs, PASSWORD);
    poster
        .post_wake(recorded(), MessageDelivery::Wake, "first")
        .unwrap();
    poster
        .post_wake(recorded(), MessageDelivery::Wake, "second")
        .unwrap();
    let texts: Vec<String> = stub
        .requests()
        .into_iter()
        .map(|r| {
            serde_json::from_str::<serde_json::Value>(&r.body).unwrap()["parts"][0]["text"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(texts, ["first", "second"]);
}

/// With no session named yet (the TUI makes one at its first prompt), one is made and shown in
/// the TUI once, then each message is posted to it; once the plugin names the TUI's own, that is
/// the target.
#[test]
fn with_no_session_named_one_is_made_once_and_the_plugins_session_takes_over() {
    let stub = opencode();
    let fs = told(&url(stub.port), None);
    let poster = poster_on(&fs, PASSWORD);
    poster
        .post_wake(recorded(), MessageDelivery::Wake, "first")
        .unwrap();
    poster
        .post_wake(recorded(), MessageDelivery::Wake, "second")
        .unwrap();
    write_rendezvous(&fs, &url(stub.port), Some("ses_theirs"));
    poster
        .post_wake(recorded(), MessageDelivery::Wake, "third")
        .unwrap();
    let routes: Vec<String> = stub
        .requests()
        .iter()
        .map(|r| format!("{} {}", r.method, r.path))
        .collect();
    assert_eq!(
        routes,
        [
            "POST /session",
            "POST /tui/select-session",
            "POST /session/ses_made/prompt_async",
            "POST /session/ses_made/prompt_async",
            "POST /session/ses_theirs/prompt_async",
        ]
    );
    assert!(stub.requests()[1].body.contains("ses_made"));
}

/// The TUI that has not said where it serves (no rendezvous yet) is not posted to: a failure that
/// left nothing, which a resend answers; once its plugin writes it the same poster posts.
#[test]
fn a_tui_that_has_not_said_where_it_serves_is_not_ready_until_it_does() {
    let stub = opencode();
    let fs = Arc::new(Rooted::temp().unwrap());
    let poster = poster_on(&fs, PASSWORD);
    let failed = poster
        .post_wake(recorded(), MessageDelivery::Wake, LINE)
        .expect_err("not ready");
    assert!(
        failed.contains("engine-opencode-feed-not-ready"),
        "{failed}"
    );
    assert!(stub.requests().is_empty());
    write_rendezvous(&fs, &url(stub.port), Some("ses_mine"));
    poster
        .post_wake(recorded(), MessageDelivery::Wake, LINE)
        .expect("posted once it is there");
    assert_eq!(stub.requests().len(), 1);
}

/// The password goes only to a server on this machine: a rendezvous that names another address is
/// refused and nothing is sent.
#[test]
fn a_rendezvous_naming_a_foreign_address_is_refused_and_nothing_is_sent() {
    let fs = told("http://203.0.113.9:4096", Some("ses_mine"));
    let failed = poster_on(&fs, PASSWORD)
        .post_wake(recorded(), MessageDelivery::Wake, LINE)
        .expect_err("foreign");
    assert!(failed.contains("engine-opencode-feed-foreign"), "{failed}");
    assert!(!failed.contains(PASSWORD), "{failed}");
}

/// A wrong password is refused by the server and said so (a failure the daemon resends), with a
/// stable code and never the password; it is not an unconfirmed post.
#[test]
fn a_refused_post_is_a_typed_failure_that_never_shows_the_password() {
    let stub = opencode();
    let fs = told(&url(stub.port), Some("ses_mine"));
    let poster = poster_on(&fs, "the-wrong-password");
    let failed = poster
        .post_wake(recorded(), MessageDelivery::Wake, LINE)
        .expect_err("refused");
    assert!(failed.contains("engine-opencode-feed-refused"), "{failed}");
    assert!(failed.contains("401"), "{failed}");
    assert!(!failed.contains("the-wrong-password"), "{failed}");
    assert!(poster.unconfirmed().is_empty());
}

/// A server nobody listens on is a failure before the request left: said, resendable, and not
/// counted as made.
#[test]
fn a_server_nobody_listens_on_is_a_failure_that_left_nothing() {
    let closed = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let fs = told(&url(closed), Some("ses_mine"));
    let poster = poster_on(&fs, PASSWORD);
    let failed = poster
        .post_wake(recorded(), MessageDelivery::Wake, LINE)
        .expect_err("unreachable");
    assert!(
        failed.contains("engine-opencode-feed-unreachable"),
        "{failed}"
    );
    assert!(failed.contains(&closed.to_string()), "{failed}");
    assert!(poster.unconfirmed().is_empty());
}

/// A request that reached the server and whose answer is a server error is counted as made (never
/// sent again: at most once) and said, once, as unconfirmed.
#[test]
fn a_server_error_after_the_request_is_counted_as_made_and_said() {
    let stub = Stub::serving(|_| (500, "boom".to_string()));
    let fs = told(&url(stub.port), Some("ses_mine"));
    let poster = poster_on(&fs, PASSWORD);
    poster
        .post_wake(recorded(), MessageDelivery::Wake, LINE)
        .expect("counted as made");
    let said = poster.unconfirmed();
    assert_eq!(said.len(), 1);
    assert_eq!(said[0].code(), "engine-opencode-feed-unconfirmed");
    assert!(poster.unconfirmed().is_empty(), "said once");
    assert_eq!(stub.requests().len(), 1, "sent once");
}

/// A connection that ends after the request was sent, with no answer, is the same: made, said.
#[test]
fn a_connection_that_ends_after_the_request_is_counted_as_made_and_said() {
    let stub = Stub::serving(|_| (0, String::new()));
    let fs = told(&url(stub.port), Some("ses_mine"));
    let poster = poster_on(&fs, PASSWORD);
    poster
        .post_wake(recorded(), MessageDelivery::Wake, LINE)
        .expect("counted as made");
    assert_eq!(poster.unconfirmed().len(), 1);
    assert_eq!(stub.requests().len(), 1, "sent once");
}

/// The password is in no Debug output of the poster.
#[test]
fn the_poster_never_shows_its_password() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let shown = format!("{:?}", poster_on(&fs, "secret-password-value"));
    assert!(!shown.contains("secret-password-value"), "{shown}");
}
