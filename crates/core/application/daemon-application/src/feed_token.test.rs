//! The token of the feed port (owner ruling 2026-12-04, rule 6) from the
//! coordinator's answer to a gate's fact.

use agent_feed_port::Gate;
use angzarr_embedded::v1::DeliveryOutcome;

use crate::feed_token::answered;

/// An Applied gate answer yields the Recorded token for that gate, the only
/// right to feed an LLM.
#[test]
fn an_applied_answer_is_the_right_to_feed_once() {
    let token = answered(Gate::OneShotHanded, DeliveryOutcome::Applied).unwrap();
    assert_eq!(token.gate(), Gate::OneShotHanded);
}

/// A DUPLICATE means the feed already happened (or is owed to nobody): do
/// nothing, so replay never feeds an agent again. Nothing else that recorded
/// nothing is a token either.
#[test]
fn a_duplicate_or_unrecorded_answer_is_no_token() {
    for outcome in [DeliveryOutcome::Duplicate, DeliveryOutcome::Unspecified] {
        assert_eq!(answered(Gate::OneShotHanded, outcome), None);
    }
}
