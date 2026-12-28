use run::domain::{TextWritten, TurnEnded, TurnStarted};

use super::*;

fn started(ids: &[&str]) -> RunEvent {
    TurnStarted {
        messages: ids.iter().map(|s| (*s).to_owned()).collect(),
    }
    .into()
}

fn wrote(turn: u32, offset: u64, text: &str) -> RunEvent {
    TextWritten {
        turn,
        offset,
        text: text.to_owned(),
    }
    .into()
}

fn ended(turn: u32, text: &str) -> RunEvent {
    TurnEnded {
        messages: vec!["m1".into()],
        how: TurnEnd::Answered,
        text: text.to_owned(),
        turn,
        pieces: 0,
        goes_on: false,
    }
    .into()
}

/// RUN-PLACE-002: a turn that ended is read whole, and a turn that was cut off is read as far as its pieces went, with what it was given.
#[test]
fn a_turn_that_ended_and_one_that_was_cut_off_are_read_from_the_record() {
    let events = [
        started(&["m1"]),
        wrote(1, 0, "the tests "),
        wrote(1, 10, "pass"),
        ended(1, "the tests pass"),
        started(&["m2"]),
        wrote(2, 0, "two of "),
        wrote(2, 7, "the tests"),
    ];
    let read = recorded(&events);
    assert_eq!(read.finished.len(), 1);
    assert_eq!(read.finished[0].text, "the tests pass");
    assert_eq!(
        read.cut,
        Some(Cut {
            turn: 2,
            messages: vec!["m2".into()],
            text: "two of the tests".into()
        })
    );
    assert_eq!(read.over, None);
}

/// A turn whose end was recorded is not cut; a piece told twice is read once.
#[test]
fn a_turn_that_ended_is_not_cut_and_a_piece_twice_is_read_once() {
    let events = [
        started(&["m1"]),
        wrote(1, 0, "a"),
        wrote(1, 0, "a"),
        ended(1, "a"),
    ];
    let read = recorded(&events);
    assert_eq!(read.cut, None);
    assert_eq!(read.finished.len(), 1);
    let events = [started(&["m1"]), wrote(1, 0, "a"), wrote(1, 0, "a")];
    assert_eq!(recorded(&events).cut.map(|c| c.text), Some("a".to_owned()));
}

/// A message that was handed over and whose turn was not begun when the record ends is still taken: the agent has it.
#[test]
fn the_messages_handed_over_are_read_also_when_no_turn_was_begun() {
    use run::domain::MessageHandedOver;
    let handed = |id: &str, following: &[&str]| -> RunEvent {
        MessageHandedOver {
            message: id.to_owned(),
            way: words::domain::Way::Wake,
            following: following.iter().map(|s| (*s).to_owned()).collect(),
        }
        .into()
    };
    let read = recorded(&[handed("m1", &["m2"]), handed("m2", &[])]);
    assert_eq!(read.handed, ["m1", "m2"]);
    assert!(read.cut.is_none());
}
