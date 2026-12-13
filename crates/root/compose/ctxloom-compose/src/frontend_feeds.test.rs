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
    assert!(feeding.poster.post(&fed(1, "hi")).is_err());
}

/// An engine with no feed has no run client, and its launch is left as it was.
#[test]
fn test_an_engine_with_no_feed_has_no_run_client() {
    let world = fixtures::World::new("nofeed");
    let wiring = world.wiring();
    let mut launch = terminal_launch(engine_opencode::NAME);
    assert!(Feeding::of(&wiring, &answer("secret"), &mut launch).is_none());
    assert!(launch.args.is_empty());
    assert!(!launch.env.contains_key(run_ports::RUN_CLIENT_VARIABLE));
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
