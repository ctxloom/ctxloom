use super::*;
use words_v2::domain::{Message, Urgency};

fn message(id: &str) -> Message {
    Message {
        id: id.into(),
        text: format!("words of {id}"),
        urgency: Urgency::Steer,
        from: "boss".into(),
        accepted: angzarr_embedded::Timestamp::constant(5, 0),
        may_wake: true,
        place: 0,
    }
}

#[test]
fn a_message_is_posted_to_its_run_as_the_run_holds_it_and_the_command_names_the_run() {
    let command = post("brisk-copper-moth.1.1", &message("m1"), false);
    assert_eq!(command.run, "brisk-copper-moth.1.1");
    assert_eq!(command.items.len(), 1);
    let item = &command.items[0];
    assert_eq!(
        (item.id.as_str(), item.text.as_str(), item.from.as_str()),
        ("m1", "words of m1", "boss")
    );
    assert_eq!(item.urgency, Urgency::Steer);
    assert!(!item.guidance && !item.passed_before);
}

#[test]
fn a_message_is_posted_with_the_place_that_the_worker_gave_it() {
    let mut m = message("m1");
    m.place = 7;
    assert_eq!(post("brisk-copper-moth.1.1", &m, false).items[0].place, 7);
}

#[test]
fn a_message_that_was_passed_to_a_run_before_says_so() {
    let command = post("brisk-copper-moth.1.2", &message("m1"), true);
    assert!(command.items[0].passed_before);
}
