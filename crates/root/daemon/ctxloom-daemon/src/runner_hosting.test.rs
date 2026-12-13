//! What a run's client is fed for a message: a driven child's own text, a
//! terminal's framed as a hook frames it.

use pending_messages::PendingMessage;
use sessions::Delivery;

use super::text_for;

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
        text_for(true, message("first task"), String::new()).as_deref(),
        Some("first task")
    );
}

/// A terminal run's client is fed the message framed as a hook frames it,
/// naming the message and its text.
#[test]
fn test_a_terminal_is_fed_the_message_framed_as_a_hook_frames_it() {
    let framed = text_for(false, message("first task"), "the user".to_string()).unwrap();
    assert!(framed.contains("first task"), "{framed}");
    assert!(framed.contains("m1"), "{framed}");
    assert_ne!(framed, "first task");
}

/// An empty driven message has nothing to feed.
#[test]
fn test_an_empty_driven_message_feeds_nothing() {
    assert_eq!(text_for(true, message(""), String::new()), None);
}
