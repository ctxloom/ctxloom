//! The sessions watched for the terminal wake (owner ruling 2026-11-18).

use std::sync::Arc;
use std::time::Duration;

use daemon_proto::v1::SessionSignal;
use pending_messages::PendingMessage;
use sessions::{SessionState, Urgency};

use crate::watches::{signal_of, SessionWatches};

const S: &str = "07070707-0707-0707-0707-070707070707";
const LONG: Duration = Duration::from_secs(600);

fn signal(wakes: &[&str], outstanding: &str) -> SessionSignal {
    SessionSignal {
        wakes: wakes.iter().map(ToString::to_string).collect(),
        outstanding_wake: outstanding.to_string(),
    }
}

#[test]
fn a_session_is_watched_while_a_watch_of_it_is_open() {
    let watches = SessionWatches::new(LONG);
    assert!(!watches.is_watched(S));
    let first = watches.open(S);
    let second = watches.open(S);
    assert!(watches.is_watched(S));
    assert_eq!(watches.watched(), [S.to_string()].into());
    drop(first);
    assert!(watches.is_watched(S), "another watch is still open");
    drop(second);
    assert!(!watches.is_watched(S));
    assert!(watches.watched().is_empty());
}

#[test]
fn the_keepalive_is_the_one_the_registry_was_given() {
    assert_eq!(SessionWatches::new(LONG).keepalive(), LONG);
}

fn pending(id: &str, urgency: Urgency) -> PendingMessage {
    PendingMessage {
        message_id: id.to_string(),
        urgency,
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
        pending("m1", Urgency::Wake),
        pending("m2", Urgency::Inform),
        pending("m3", Urgency::Steer),
        pending("m4", Urgency::Wake),
    ];
    assert_eq!(
        signal_of(&messages, Some(&state)),
        signal(&["m1", "m4"], "0123456789abcdef")
    );
    assert_eq!(signal_of(&messages, None), signal(&["m1", "m4"], ""));
}

#[test]
fn the_watches_are_shared() {
    let watches: Arc<SessionWatches> = SessionWatches::new(LONG);
    let again = Arc::clone(&watches);
    let _watch = watches.open(S);
    assert!(again.is_watched(S));
}
