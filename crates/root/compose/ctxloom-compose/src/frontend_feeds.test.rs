//! The run client's pieces: the resume hold that survives a restart, and the
//! poster that puts a fed message on claude's socket as a user line.

use run_control::frontend::{Fed, ResumeHold, WakePoster};

use super::{DiskResume, Feeding};
use crate::fixtures;
use daemon_proto::v1;
use run_ports::{Launch, LaunchAt, LaunchKind, Stdio, TurnCommand};

fn fed(sequence: u64, text: &str) -> Fed {
    Fed {
        sequence,
        message_id: format!("m{sequence}"),
        text: text.to_string(),
    }
}

/// The hold keeps the last sequence handled on disk, so a client started again resumes after it; it
/// moves forward only, and a hold never written holds none.
#[test]
fn test_the_resume_hold_survives_a_restart_and_moves_forward_only() {
    let root = fixtures::root();
    let path = root.root().join("s.resumed");
    let hold = DiskResume::at(fixtures::fs(), path.clone());
    assert_eq!(hold.after(), 0);
    hold.advance(7);
    hold.advance(3);
    assert_eq!(hold.after(), 7);
    assert_eq!(DiskResume::at(fixtures::fs(), path).after(), 7);
}

fn terminal_launch(engine: &str) -> Launch {
    let mut launch = Launch::new(
        LaunchKind::Terminal,
        engine,
        Stdio::Inherit,
        TurnCommand::new("engine"),
    );
    launch.at = LaunchAt {
        session: "6f1f0c3e-9a47-4a52-8a2e-0c7a8b0e1d11".to_string(),
        run: "run-1".to_string(),
        ..LaunchAt::default()
    };
    launch
}

fn answer(credential: &str) -> v1::Run {
    v1::Run {
        attach_credential: credential.to_string(),
        ..v1::Run::default()
    }
}

/// claude's terminal run gets a client: its launch names the socket it listens on, and the feed
/// posts there; a socket nothing listens on refuses the post, which the client answers as a refusal.
#[test]
fn test_a_claude_terminal_has_a_client_and_a_post_to_a_dead_socket_is_refused() {
    let world = fixtures::World::new("feeding");
    let wiring = world.wiring();
    let mut launch = terminal_launch(engine_claude::NAME);
    let feeding = Feeding::of(&wiring, &answer("secret"), &mut launch).unwrap();
    assert!(launch.args.contains(&"--messaging-socket-path".to_string()));
    assert_eq!(
        launch
            .env
            .get(run_ports::RUN_CLIENT_VARIABLE)
            .map(String::as_str),
        Some("1")
    );
    assert!(block_on(feeding.poster.post(&fed(1, "hi"))).is_err());
}

/// An engine no feed claims has no run client, and its launch is left as it was.
#[test]
fn test_an_engine_with_no_feed_has_no_run_client() {
    let world = fixtures::World::new("nofeed");
    let wiring = world.wiring();
    let mut launch = terminal_launch("mock");
    assert!(Feeding::of(&wiring, &answer("secret"), &mut launch).is_none());
    assert!(launch.args.is_empty());
    assert!(!launch.env.contains_key(run_ports::RUN_CLIENT_VARIABLE));
}

/// Runs `future` to its end on a runtime of its own, as the client's task does (a post goes to a
/// blocking thread of it).
fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
        .block_on(future)
}

/// An opencode terminal run gets a client: its launch asks for port 0 and names the password only
/// in its environment and the rendezvous its plugin writes, the run client is marked, and the feed
/// posts the fed message to the server that rendezvous names, as the prompt of the session it
/// names, with that password.
#[test]
fn test_an_opencode_terminal_has_a_client_that_posts_where_its_plugin_says_with_its_password() {
    use std::io::{Read, Write};
    let world = fixtures::World::new("opencode-feed");
    let wiring = world.wiring();
    let mut launch = terminal_launch(engine_opencode::NAME);
    let feeding = Feeding::of(&wiring, &answer("secret"), &mut launch).unwrap();
    let at = launch
        .args
        .iter()
        .position(|a| a == "--port")
        .expect("a port");
    assert_eq!(launch.args[at + 1], "0");
    let password = launch.env["OPENCODE_SERVER_PASSWORD"].clone();
    assert!(!launch.args.iter().any(|a| a.contains(&password)));
    assert_eq!(
        launch
            .env
            .get(run_ports::RUN_CLIENT_VARIABLE)
            .map(String::as_str),
        Some("1")
    );
    let rendezvous = launch.env[engine_opencode::RENDEZVOUS_VARIABLE].clone();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 8192];
        let n = stream.read(&mut buf).unwrap();
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\ntrue"
        );
        String::from_utf8_lossy(&buf[..n]).to_string()
    });
    wiring
        .fs()
        .write_atomic(
            std::path::Path::new(&rendezvous),
            format!(r#"{{"url":"http://127.0.0.1:{port}","session":"ses_mine"}}"#).as_bytes(),
            file_system::Perms::Exact(os::Mode::from_bits(0o600)),
        )
        .unwrap();
    block_on(feeding.poster.post(&fed(1, "hi"))).expect("posted");
    let request = server.join().unwrap();
    assert!(
        request.starts_with("POST /session/ses_mine/prompt_async"),
        "{request}"
    );
    assert!(request.contains("\"text\":\"hi\""), "{request}");
    use base64::Engine as _;
    let basic = base64::engine::general_purpose::STANDARD.encode(format!("opencode:{password}"));
    assert!(
        request.to_ascii_lowercase().contains(&format!(
            "authorization: basic {}",
            basic.to_ascii_lowercase()
        )),
        "{request}"
    );
    assert!(feeding.unconfirmed().is_empty());
}

/// A post whose end the engine cannot confirm is counted as made and said as a notice of the run's
/// end, once.
#[test]
fn test_an_unconfirmed_post_is_said_once_as_a_notice() {
    use std::io::Read;
    let world = fixtures::World::new("opencode-unconfirmed");
    let wiring = world.wiring();
    let mut launch = terminal_launch(engine_opencode::NAME);
    let feeding = Feeding::of(&wiring, &answer("secret"), &mut launch).unwrap();
    let rendezvous = launch.env[engine_opencode::RENDEZVOUS_VARIABLE].clone();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 8192];
        let _ = stream.read(&mut buf);
        // The connection ends with no answer.
    });
    wiring
        .fs()
        .write_atomic(
            std::path::Path::new(&rendezvous),
            format!(r#"{{"url":"http://127.0.0.1:{port}","session":"ses_mine"}}"#).as_bytes(),
            file_system::Perms::Exact(os::Mode::from_bits(0o600)),
        )
        .unwrap();
    block_on(feeding.poster.post(&fed(1, "hi"))).expect("counted as made, not refused");
    server.join().unwrap();
    let said = feeding.unconfirmed();
    assert_eq!(said.len(), 1);
    assert!(matches!(
        said[0],
        library_application::Notice::FeedUnconfirmed { .. }
    ));
    assert!(feeding.unconfirmed().is_empty(), "said once");
}

/// A run the daemon gave no credential has no client, even on claude.
#[test]
fn test_a_run_without_a_credential_has_no_run_client() {
    let world = fixtures::World::new("nocred");
    let wiring = world.wiring();
    let mut launch = terminal_launch(engine_claude::NAME);
    assert!(Feeding::of(&wiring, &answer(""), &mut launch).is_none());
    assert!(launch.args.is_empty());
}
