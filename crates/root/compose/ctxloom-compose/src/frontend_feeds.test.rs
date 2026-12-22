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
        delivery: sessions::Delivery::Wake,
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

/// A new run's client resumes after nothing: what an earlier run of the session handled are
/// sequences of that run's own stream, and resuming after them would drop this run's messages.
#[test]
fn test_a_new_run_does_not_resume_after_an_earlier_runs_sequences() {
    let world = fixtures::World::new("next-run");
    let wiring = world.wiring();
    let client = |run: &str| {
        let mut launch = terminal_launch(engine_claude::NAME);
        launch.at.run = run.to_string();
        Feeding::of(&wiring, &answer("secret"), &mut launch).expect("a client")
    };
    let earlier = client("run-1");
    let held = earlier.resume.path.parent().expect("a directory");
    wiring
        .fs()
        .create_dir_all(held, os::Mode::from_bits(0o700))
        .unwrap();
    earlier.resume.advance(40);
    assert_eq!(
        DiskResume::at(wiring.fs(), earlier.resume.path.clone()).after(),
        40,
        "the earlier run's point is on disk"
    );
    let next = client("run-2");
    assert_eq!(next.resume.after(), 0);
    assert_eq!(
        DiskResume::at(wiring.fs(), next.resume.path.clone()).after(),
        0,
        "nothing of the earlier run is left on disk"
    );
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
/// in its environment and the rendezvous its plugin writes, and the feed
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

/// A feed that records the delivery each post named.
struct Seen(std::sync::Mutex<Vec<agent_feed_port::MessageDelivery>>);

impl agent_feed_port::AgentFeed for Seen {
    fn post_wake(
        &self,
        _: agent_feed_port::Recorded,
        delivery: agent_feed_port::MessageDelivery,
        _: &str,
    ) -> Result<(), String> {
        self.0.lock().unwrap().push(delivery);
        Ok(())
    }
}

/// The delivery the daemon recorded for a fed message reaches the engine's feed: a steer is posted
/// as a steer and an urgent as an urgent, not all as wakes.
#[test]
fn test_a_fed_message_is_posted_with_the_delivery_it_was_recorded_with() {
    use agent_feed_port::MessageDelivery as M;
    let seen = std::sync::Arc::new(Seen(Default::default()));
    let poster = super::SocketWake::new(seen.clone(), "r1");
    for delivery in [
        sessions::Delivery::Wake,
        sessions::Delivery::Steer,
        sessions::Delivery::Urgent,
        sessions::Delivery::Interrupt,
    ] {
        let mut fed = fed(1, "x");
        fed.delivery = delivery;
        block_on(poster.post(&fed)).expect("posted");
    }
    assert_eq!(
        *seen.0.lock().unwrap(),
        [M::Wake, M::Steer, M::Urgent, M::Interrupt]
    );
}

/// Each engine's terminal declares the same deliveries as the sessions domain's table, so a send the
/// aggregate accepts for a primary is one the terminal's poster can place.
#[test]
fn test_the_sessions_table_of_terminal_deliveries_is_the_adapters() {
    for (engine, terminal) in [
        (
            engine_claude::NAME,
            Box::new(engine_claude::TerminalWake) as Box<dyn run_ports::TerminalWake>,
        ),
        (
            engine_opencode::NAME,
            Box::new(engine_opencode::TerminalWake::new(fixtures::fs())),
        ),
    ] {
        let adapter: Vec<&str> = terminal.deliveries().iter().map(|d| d.name()).collect();
        let table: Vec<&str> = sessions::terminal_deliveries(engine)
            .iter()
            .map(|d| sessions::delivery_word(*d))
            .collect();
        assert_eq!(adapter, table, "{engine}");
    }
}
