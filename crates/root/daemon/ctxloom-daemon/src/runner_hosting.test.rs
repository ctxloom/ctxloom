//! What a run's client is fed for a message: a driven child's own text, a
//! terminal's framed as a hook frames it.

use delivery::PendingMessage;
use sessions::Delivery;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use daemon_api_grpc::ControlEvents;

use super::{text_for, Heard};

fn message(text: &str) -> PendingMessage {
    PendingMessage {
        message_id: "m1".to_string(),
        delivery: Delivery::Wake,
        text: text.to_string(),
        sender: None,
        sender_turn: None,
        in_reply_to: None,
    }
}

/// A driven child is given the message's own text, so its engine reads what
/// was sent and nothing around it.
#[test]
fn test_a_driven_child_is_fed_the_messages_own_text() {
    assert_eq!(
        text_for(true, message("first task"), String::new(), false).as_deref(),
        Some("first task")
    );
}

/// A terminal run's client is fed the message framed as a hook frames it,
/// naming the message and its text.
#[test]
fn test_a_terminal_is_fed_the_message_framed_as_a_hook_frames_it() {
    let framed = text_for(false, message("first task"), "the user".to_string(), false).unwrap();
    assert!(framed.contains("first task"), "{framed}");
    assert!(framed.contains("m1"), "{framed}");
    assert_ne!(framed, "first task");
}

/// An empty driven message has nothing to feed.
#[test]
fn test_an_empty_driven_message_feeds_nothing() {
    assert_eq!(text_for(true, message(""), String::new(), false), None);
    assert_eq!(text_for(true, message(""), String::new(), true), None);
}

/// A retry of a turn lost partway tells the engine so, in one line before the message's own text:
/// to a driven child as plain text, to a terminal inside the frame of the message.
#[test]
fn test_a_retry_is_fed_with_the_line_that_says_it_is_one() {
    let driven = text_for(true, message("first task"), String::new(), true).unwrap();
    assert_eq!(
        driven,
        "This message is a retry: the turn that carried it was lost partway, so some of its work may already be done. Check before redoing it.\n\nfirst task"
    );
    let framed = text_for(false, message("first task"), "the user".to_string(), true).unwrap();
    assert!(framed.contains(super::RETRY_LINE), "{framed}");
    assert!(framed.contains("first task"), "{framed}");
    let plain = text_for(true, message("first task"), String::new(), false).unwrap();
    assert!(!plain.contains("retry"), "{plain}");
}

/// A clock a test moves.
struct Ticking(AtomicU64);

impl daemon_application::Monotonic for Ticking {
    fn now(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.0.load(Ordering::SeqCst))
    }
}

/// A runner's open control stream is its run's runner holder alive in the daemon's liveness, and the lease's time starts when the stream ends: the stream the daemon holds for a run is exactly the holder a lease of the run's runner names.
#[test]
fn test_a_runners_control_stream_keeps_its_runner_holder_alive() {
    let clock = Arc::new(Ticking(AtomicU64::new(0)));
    let liveness = Arc::new(daemon_application::Liveness::new(clock.clone()));
    let events = Arc::new(Heard {
        liveness: Some(Arc::clone(&liveness)),
    });
    let run = "0195f0a4-7b1e-7000-8000-000000000001";
    let holder = daemon_application::runner_holder(run);
    let stream = Arc::clone(&events).holding(run).expect("a stream is held");
    clock.0.store(1_000, Ordering::SeqCst);
    assert!(!liveness.is_silent(run, &holder, 30), "alive while open");
    drop(stream);
    assert!(
        !liveness.is_silent(run, &holder, 30),
        "its time starts at the end"
    );
    clock.0.store(1_031, Ordering::SeqCst);
    assert!(liveness.is_silent(run, &holder, 30));
    let none = Arc::new(Heard { liveness: None });
    assert!(
        none.holding(run).is_none(),
        "a daemon with no liveness holds nothing"
    );
}
