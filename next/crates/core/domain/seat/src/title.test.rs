//! Titles: asked for once for each conversation, taken once, and the person's own stays until the next clear.

use crate::domain::*;
use crate::testing::*;
use crate::words::{Ending, Way};

fn clear(caller: Caller) -> ClearSeat {
    ClearSeat { caller }
}

fn wanted(events: &[SeatEvent]) -> Vec<(u32, String)> {
    events
        .iter()
        .filter_map(|e| match e {
            SeatEvent::TitleWanted(w) => Some((w.key, w.text.clone())),
            _ => None,
        })
        .collect()
}

fn title(key: u32, title: &str) -> RecordTitle {
    RecordTitle {
        key,
        title: title.to_owned(),
    }
}

fn retitle(title: &str, caller: Caller) -> RetitleSeat {
    RetitleSeat {
        title: title.to_owned(),
        caller,
    }
}

#[test]
fn the_task_is_the_first_message_and_a_title_is_wanted_of_it_once() {
    let mut w = World::new();
    let events = w.cmd(open_child()).expect("opened");
    assert_eq!(wanted(&events), [(0, "text of t1".to_owned())]);
    let events = w.cmd(send("m2", Way::Wake, person())).expect("accepted");
    assert!(wanted(&events).is_empty(), "one ask for a conversation");
}

#[test]
fn the_answer_is_taken_once_and_made_safe() {
    let mut w = World::working();
    let events = w.fact(title(0, "\u{1b}[31m\"Checking tests\"\nmore"));
    let [SeatEvent::TitleSet(set)] = events.as_slice() else {
        panic!("{events:?}")
    };
    assert_eq!((set.title.as_str(), set.by_hand), ("Checking tests", false));
    assert!(
        w.fact(title(0, "Another")).is_empty(),
        "a replay or a second answer sets nothing"
    );
}

#[test]
fn an_answer_for_a_conversation_that_was_not_asked_or_is_over_sets_nothing() {
    let mut w = World::working();
    assert!(w.fact(title(7, "Never asked")).is_empty());
    w.cmd(clear(person())).expect("cleared");
    assert!(
        w.fact(title(0, "Late")).is_empty(),
        "the conversation before it"
    );
}

#[test]
fn a_failed_call_ends_the_asking_and_asks_no_more() {
    let mut w = World::working();
    let failed = RecordTitleFailed {
        key: 0,
        why: "usage limit".to_owned(),
    };
    assert_eq!(names(&w.fact(failed.clone())), ["TitleFailed"]);
    assert!(w.fact(failed).is_empty());
    assert!(
        w.fact(title(0, "After")).is_empty(),
        "no title after a call that is over"
    );
    let events = w.cmd(send("m2", Way::Wake, person())).expect("accepted");
    assert!(wanted(&events).is_empty(), "no loop of asking");
}

#[test]
fn a_clear_begins_the_next_conversation_whose_first_message_is_asked_of_again() {
    let mut w = World::working();
    w.cmd(clear(person())).expect("cleared");
    let events = w.cmd(send("m3", Way::Wake, person())).expect("accepted");
    assert_eq!(wanted(&events), [(1, "text of m3".to_owned())]);
    w.fact(ended(RUN1, Ending::Cleared, 100));
    let events = w.fact(title(1, "Writing docs"));
    let [SeatEvent::TitleSet(set)] = events.as_slice() else {
        panic!()
    };
    assert_eq!(set.key, 1);
}

#[test]
fn the_title_that_the_person_set_stays_and_the_model_does_not_replace_it() {
    let mut w = World::working();
    let events = w.cmd(retitle("Night work", person())).expect("set");
    let [SeatEvent::TitleSet(set)] = events.as_slice() else {
        panic!()
    };
    assert_eq!(
        (set.title.as_str(), set.by_hand, set.key),
        ("Night work", true, 0)
    );
    assert!(w.fact(title(0, "Made")).is_empty());
}

#[test]
fn only_the_person_sets_a_title_by_hand() {
    let mut w = World::working();
    let refused = w
        .cmd(retitle("x", agent(BOSS)))
        .expect_err("refused")
        .rejection::<NotThePerson>()
        .is_some();
    assert!(refused);
    assert!(w
        .cmd(retitle("  \u{1b}[0m ", person()))
        .expect("nothing to set")
        .is_empty());
}

#[test]
fn a_clear_that_a_person_types_is_the_next_conversation_too() {
    let mut w = World::working();
    w.fact(started(RUN1, "conv-2"));
    let events = w.cmd(send("m2", Way::Wake, person())).expect("accepted");
    assert_eq!(wanted(&events)[0].0, 1);
}
