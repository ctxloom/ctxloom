use super::*;
use words_v2::domain::{Message, Urgency};

fn taken(run: &str) -> MessageTaken {
    MessageTaken {
        message: Message {
            id: "m1".into(),
            text: "words".into(),
            urgency: Urgency::Steer,
            from: "boss".into(),
            accepted: angzarr_embedded::Timestamp::constant(5, 0),
            may_wake: true,
        },
        run: run.into(),
    }
}

#[test]
fn a_message_taken_for_a_run_is_posted_to_that_run_as_the_run_holds_it() {
    let (root, command) = post(&taken("brisk-copper-moth.1.1")).expect("posted");
    assert_eq!(root, RunRoot::of(crate::run_root("brisk-copper-moth.1.1")));
    assert_eq!(command.items.len(), 1);
    let item = &command.items[0];
    assert_eq!(
        (item.id.as_str(), item.text.as_str(), item.from.as_str()),
        ("m1", "words", "boss")
    );
    assert_eq!(item.urgency, Urgency::Steer);
    assert!(!item.guidance);
    assert_eq!(item.accepted, angzarr_embedded::Timestamp::constant(5, 0));
}

#[test]
fn a_message_that_no_run_is_to_have_now_is_posted_to_none() {
    assert!(post(&taken("")).is_none());
}
