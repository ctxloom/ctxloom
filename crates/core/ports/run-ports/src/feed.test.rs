//! The token of the feed port (owner ruling 2026-12-04, rule 6): built only
//! from an answer that recorded the gate's fact.

use angzarr_embedded::v1::DeliveryOutcome;

use crate::{
    AgentFeed, Basis, ChildError, ChildMessage, Gap, Gate, MessageDelivery, NoFeed, Recorded,
};

#[test]
fn an_applied_answer_is_the_right_to_feed_once() {
    let token = Recorded::answered(Gate::WakeIssued, DeliveryOutcome::Applied).unwrap();
    assert_eq!(token.basis(), Basis::Answered(Gate::WakeIssued));
}

// A DUPLICATE means the feed already happened (or is owed to nobody): do
// nothing. Nothing else that recorded nothing is a token either.
#[test]
fn a_duplicate_or_unrecorded_answer_is_no_token() {
    for outcome in [DeliveryOutcome::Duplicate, DeliveryOutcome::Unspecified] {
        assert_eq!(Recorded::answered(Gate::WakeIssued, outcome), None);
    }
    assert!(Recorded::applied(Gate::WakeIssued, true).is_some());
    assert_eq!(Recorded::applied(Gate::WakeIssued, false), None);
}

#[test]
fn a_site_without_a_record_says_which_gap_it_is() {
    assert_eq!(
        Recorded::ungated(Gap::ClearNotRecorded).basis(),
        Basis::Ungated(Gap::ClearNotRecorded)
    );
    assert_eq!(
        Recorded::folded(Gate::TurnQueued).basis(),
        Basis::Folded(Gate::TurnQueued)
    );
}

// A medium implements what it takes; a feed it does not take is refused
// and puts nothing anywhere.
#[test]
fn a_feed_takes_only_the_inputs_it_implements() {
    let feed = NoFeed;
    let token = || Recorded::folded(Gate::TurnQueued);
    assert!(matches!(
        feed.send(token(), ChildMessage::new("m", "t"), MessageDelivery::Wake),
        Err(ChildError::Closed)
    ));
    assert!(matches!(feed.clear(token()), Err(ChildError::Closed)));
    assert!(feed.post_wake(token(), "line").is_err());
    assert!(!feed.carries_context("UserPromptSubmit"));
    assert_eq!(feed.hand_context(token(), "UserPromptSubmit", "c"), None);
}
