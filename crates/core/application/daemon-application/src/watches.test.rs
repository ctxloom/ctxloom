//! The pace and signal of a watch for the terminal wake (owner ruling
//! 2026-11-18); whether a session is watched is its recorded watchers.

use std::sync::Arc;
use std::time::Duration;

use daemon_proto::v1::SessionSignal;
use pending_messages::PendingMessage;
use sessions::{Delivery, SessionState};

use crate::watches::{signal_of, WatchPace};

const LONG: Duration = Duration::from_secs(600);

fn signal(wakes: &[&str], outstanding: &str) -> SessionSignal {
    SessionSignal {
        wakes: wakes.iter().map(ToString::to_string).collect(),
        outstanding_wake: outstanding.to_string(),
        woken: Vec::new(),
    }
}

#[test]
fn test_keepalive_is_the_one_the_pace_was_given() {
    assert_eq!(WatchPace::new(LONG).keepalive(), LONG);
}

fn pending(id: &str, delivery: Delivery) -> PendingMessage {
    PendingMessage {
        message_id: id.to_string(),
        delivery,
        text: String::new(),
        sender: None,
        in_reply_to: None,
    }
}

#[test]
fn the_signal_is_the_pending_wakes_in_order_and_the_outstanding_wake() {
    let state = SessionState {
        wake_outstanding: "0123456789abcdef".to_string(),
        ..SessionState::default()
    };
    let messages = [
        pending("m1", Delivery::Wake),
        pending("m2", Delivery::Steer),
        pending("m3", Delivery::Steer),
        pending("m4", Delivery::Wake),
    ];
    assert_eq!(
        signal_of(&messages, Some(&state)),
        signal(&["m1", "m4"], "0123456789abcdef")
    );
    assert_eq!(signal_of(&messages, None), signal(&["m1", "m4"], ""));
}

// Rule 6, R3: the signal carries the session's folded `woken`, so a restarted
// poster starts from the ids already woken for.
#[test]
fn test_the_signal_carries_the_ids_already_woken_for() {
    let state = SessionState {
        woken: vec!["m1".to_string()],
        ..SessionState::default()
    };
    let messages = [pending("m1", Delivery::Wake)];
    assert_eq!(signal_of(&messages, Some(&state)).woken, ["m1"]);
    assert!(signal_of(&messages, None).woken.is_empty());
}

#[test]
fn test_pace_is_shared_between_watches() {
    let pace: Arc<WatchPace> = WatchPace::new(LONG);
    let again = Arc::clone(&pace);
    assert_eq!(again.keepalive(), pace.keepalive());
}
