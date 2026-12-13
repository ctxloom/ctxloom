//! The signal of a watch for the terminal wake (owner ruling
//! 2026-11-18); whether a session is watched is its recorded watchers.

use daemon_proto::v1::SessionSignal;
use pending_messages::PendingMessage;
use sessions::{Delivery, SessionState};

use crate::watches::signal_of;

fn signal(wakes: &[&str], outstanding: &str) -> SessionSignal {
    SessionSignal {
        wakes: wakes.iter().map(ToString::to_string).collect(),
        outstanding_wake: outstanding.to_string(),
        woken: Vec::new(),
    }
}

fn pending(id: &str, delivery: Delivery) -> PendingMessage {
    PendingMessage {
        message_id: id.to_string(),
        delivery,
        text: String::new(),
        sender: None,
        in_reply_to: None,
        sender_turn: None,
    }
}

/// A watch's signal lists the ids of the pending wake-delivery messages in
/// order, leaving out steers, and carries the session's outstanding wake nonce,
/// or none for an unknown session.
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

/// Rule 6, R3: the signal carries the session's folded `woken`, so a restarted
/// poster starts from the ids already woken for.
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
