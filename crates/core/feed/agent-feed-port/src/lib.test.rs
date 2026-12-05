//! The token of the feed port (owner ruling 2026-12-04, rule 6): built only
//! from an answer that recorded the gate's fact.

use angzarr_embedded::v1::DeliveryOutcome;

use crate::{Gate, Recorded};

#[test]
fn an_applied_answer_is_the_right_to_feed_once() {
    let token = Recorded::answered(Gate::WakeIssued, DeliveryOutcome::Applied).unwrap();
    assert_eq!(token.gate(), Gate::WakeIssued);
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

// A buffered entry exists only because its `TurnQueued` was recorded: its
// token is the turn gate's, and nothing else's.
#[test]
fn a_buffered_entry_is_the_right_for_the_turn_gate_alone() {
    assert_eq!(Recorded::pending().gate(), Gate::TurnQueued);
}
