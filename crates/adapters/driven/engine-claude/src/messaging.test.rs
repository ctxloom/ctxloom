//! claude's messaging socket as the terminal wake posts to it (owner ruling
//! 2026-11-18; the wire measured live by `just validate-wake-claude`).

use std::io;

use agent_feed_port::AgentFeed;
use agent_feed_port::{Gate, MessageDelivery, Recorded};

use crate::messaging::{
    messaging_wake, priority, wire, TerminalWake, SOCKET_VARIABLE, TOKEN_VARIABLE,
};

const LINE: &str = "ctxloom: wake 0123456789abcdef";

fn exported<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |name| {
        pairs
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.to_string())
    }
}

/// The wake post is an auth line carrying the token when claude exported one, then the single user message line carrying claude's priority at its top level (a priority inside `message` is ignored by claude), each on its own line.
#[test]
fn the_post_is_the_auth_line_then_the_user_line() {
    assert_eq!(
        wire("tok-1", LINE, MessageDelivery::Steer),
        format!(
            "{{\"type\":\"auth\",\"token\":\"tok-1\"}}\n{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"{LINE}\"}},\"priority\":\"next\"}}\n"
        )
    );
    assert_eq!(
        wire("", LINE, MessageDelivery::Wake),
        format!("{{\"type\":\"user\",\"message\":{{\"role\":\"user\",\"content\":\"{LINE}\"}},\"priority\":\"later\"}}\n"),
        "no token, no auth line"
    );
}

/// The terminal's table (Captain, 2026-12-18): wake waits for the turn to end, steer is read inside the turn after the running tool, urgent ends the turn and is the next one; interrupt is not offered, so it is lowered to urgent before it gets here and carries urgent's priority.
#[test]
fn each_kind_has_the_priority_claude_measured_for_it() {
    assert_eq!(priority(MessageDelivery::Wake), "later");
    assert_eq!(priority(MessageDelivery::Steer), "next");
    assert_eq!(priority(MessageDelivery::Urgent), "now");
    assert_eq!(priority(MessageDelivery::Interrupt), "now");
}

/// The terminal offers no interrupt: claude's socket cannot cancel a running tool.
#[test]
fn the_terminal_offers_wake_steer_and_urgent_and_no_interrupt() {
    use engine_ports::TerminalWake as _;
    assert_eq!(
        TerminalWake.deliveries(),
        &[
            MessageDelivery::Wake,
            MessageDelivery::Steer,
            MessageDelivery::Urgent
        ]
    );
}

/// A wake is bound only when claude exported a non-empty messaging socket path.
#[test]
fn a_wake_is_bound_only_where_claude_exported_its_socket() {
    assert!(messaging_wake(&exported(&[])).is_none());
    assert!(messaging_wake(&exported(&[(SOCKET_VARIABLE, "")])).is_none());
    assert!(messaging_wake(&exported(&[(SOCKET_VARIABLE, "/tmp/cc-socks/1.sock")])).is_some());
}

/// A bound wake's debug output names its socket and never its token.
#[test]
fn a_bound_wake_never_shows_its_token() {
    let wake = messaging_wake(&exported(&[
        (SOCKET_VARIABLE, "/tmp/cc-socks/1.sock"),
        (TOKEN_VARIABLE, "secret-token-value"),
    ]))
    .unwrap();
    let shown = format!("{wake:?}");
    assert!(shown.contains("/tmp/cc-socks/1.sock"), "{shown}");
    assert!(!shown.contains("secret-token-value"), "{shown}");
}

/// Posting to a socket nobody listens on fails with a message naming the socket and never the token, without panicking.
#[test]
fn a_post_to_no_listener_fails_saying_where() {
    let wake = messaging_wake(&exported(&[
        (SOCKET_VARIABLE, "/nonexistent/ctxloom-wake-test.sock"),
        (TOKEN_VARIABLE, "secret-token-value"),
    ]))
    .unwrap();
    let failed = wake
        .post_wake(
            Recorded::applied(Gate::TurnQueued, true).expect("a recorded wake"),
            MessageDelivery::Wake,
            LINE,
        )
        .unwrap_err();
    assert!(
        failed.contains("/nonexistent/ctxloom-wake-test.sock"),
        "{failed}"
    );
    assert!(!failed.contains("secret-token-value"), "{failed}");
}

fn terminal_launch(engine: &str) -> engine_ports::Launch {
    engine_ports::Launch::new(
        engine_ports::LaunchKind::Terminal,
        engine,
        engine_ports::Stdio::Inherit,
        engine_ports::TurnCommand::new("claude"),
    )
}

/// claude's terminal is claimed with its messaging socket flag naming the rendezvous, and a poster
/// on that socket comes back.
#[test]
fn claude_claims_its_terminal_and_names_the_socket_it_listens_on() {
    use engine_ports::TerminalWake as _;
    let mut launch = terminal_launch(crate::NAME);
    let poster = TerminalWake.prepare(&mut launch, std::path::Path::new("/tmp/r.sock"));
    assert!(poster.is_some());
    assert_eq!(
        launch.args,
        vec![
            "--messaging-socket-path".to_string(),
            "/tmp/r.sock".to_string()
        ]
    );
}

/// Another engine's terminal is not claude's to claim, and its launch is left as it was.
#[test]
fn claude_leaves_another_engines_terminal_alone() {
    use engine_ports::TerminalWake as _;
    let mut launch = terminal_launch("opencode");
    assert!(TerminalWake
        .prepare(&mut launch, std::path::Path::new("/tmp/r.sock"))
        .is_none());
    assert!(launch.args.is_empty());
}

/// A post that began and then failed is unknown, not refused: it is counted as made and said once, and
/// never posted again (rule 6, at most once). Only a post that wrote nothing (no socket, nobody
/// listening) is a refusal the daemon owes again.
#[test]
fn a_post_that_began_and_failed_is_unconfirmed_not_refused() {
    let wake = messaging_wake(&exported(&[(SOCKET_VARIABLE, "/tmp/cc.sock")])).unwrap();
    for kind in [
        io::ErrorKind::TimedOut,
        io::ErrorKind::WouldBlock,
        io::ErrorKind::BrokenPipe,
    ] {
        assert_eq!(wake.settle(Err(io::Error::from(kind))), Ok(()), "{kind:?}");
    }
    assert_eq!(wake.unconfirmed().len(), 3);
    assert!(wake.unconfirmed().is_empty(), "each is said once");
    for kind in [io::ErrorKind::NotFound, io::ErrorKind::ConnectionRefused] {
        assert!(wake.settle(Err(io::Error::from(kind))).is_err(), "{kind:?}");
    }
    assert!(wake.unconfirmed().is_empty());
}
