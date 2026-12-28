//! What ends a one-off request before its agent does, each guard alone, so that one taken out fails at once.

use run::domain::{RunEvent, TurnEnded};
use run::words::TurnEnd;

use super::reason_to_stop;

fn turn(how: TurnEnd) -> RunEvent {
    TurnEnded {
        messages: vec!["m1".into()],
        how,
        text: "the tests pass".into(),
        turn: 0,
        pieces: 0,
        goes_on: false,
    }
    .into()
}

fn nobody_declined() -> tokio::sync::watch::Receiver<Option<String>> {
    tokio::sync::watch::channel(None).1
}

#[test]
fn nothing_ends_a_request_whose_turn_has_not_ended_and_whose_asks_stand() {
    assert_eq!(reason_to_stop(&[], &nobody_declined()), None);
}

#[test]
fn the_end_of_the_first_turn_ends_it_with_no_unanswered_ask() {
    for how in [TurnEnd::Answered, TurnEnd::Failed] {
        assert_eq!(
            reason_to_stop(&[turn(how)], &nobody_declined()),
            Some(None),
            "{how:?}"
        );
    }
}

#[test]
fn a_declined_ask_ends_it_and_names_the_call() {
    let (tx, rx) = tokio::sync::watch::channel(None);
    tx.send(Some("call-1".to_owned())).unwrap();
    assert_eq!(reason_to_stop(&[], &rx), Some(Some("call-1".to_owned())));
}

#[test]
fn a_declined_ask_comes_before_the_end_of_a_turn_that_followed_it() {
    // The agent is told that nobody answered, and its turn may end after that: the request ended at the ask.
    let (tx, rx) = tokio::sync::watch::channel(None);
    tx.send(Some("call-1".to_owned())).unwrap();
    assert_eq!(
        reason_to_stop(&[turn(TurnEnd::Answered)], &rx),
        Some(Some("call-1".to_owned()))
    );
}

/// The usage limit is the body's to end, with its time: the request stops nothing at it, whichever comes first.
#[test]
fn a_turn_that_ended_at_the_usage_limit_does_not_end_the_request_by_a_stop_of_its_own() {
    assert_eq!(
        reason_to_stop(&[turn(TurnEnd::Limit)], &nobody_declined()),
        None
    );
}
