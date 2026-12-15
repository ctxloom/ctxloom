//! The token of the feed port (owner ruling 2026-12-04, rule 6): built only
//! from an answer that recorded the gate's fact.

use angzarr_embedded::v1::DeliveryOutcome;

use crate::{Cause, Gate, Recorded};

/// An Applied gate answer yields the Recorded token for that gate, the only
/// right to feed an LLM.
#[test]
fn an_applied_answer_is_the_right_to_feed_once() {
    let token = Recorded::answered(Gate::WakeIssued, DeliveryOutcome::Applied).unwrap();
    assert_eq!(token.gate(), Gate::WakeIssued);
}

/// A DUPLICATE means the feed already happened (or is owed to nobody): do
/// nothing. Nothing else that recorded nothing is a token either.
#[test]
fn a_duplicate_or_unrecorded_answer_is_no_token() {
    for outcome in [DeliveryOutcome::Duplicate, DeliveryOutcome::Unspecified] {
        assert_eq!(Recorded::answered(Gate::WakeIssued, outcome), None);
    }
    assert!(Recorded::applied(Gate::WakeIssued, true).is_some());
    assert_eq!(Recorded::applied(Gate::WakeIssued, false), None);
}

/// A runner told to feed or clear, citing the page that recorded it, holds the right for that page's gate.
#[test]
fn a_runner_cited_its_recorded_page_holds_the_right_for_its_gate() {
    let page = Cause::on("ctxloom.runs", "0b6c2f1e-6b0d-5a43-9e0f-2d1f4c3b2a10", 4);
    for gate in [
        Gate::TurnQueued,
        Gate::ClearHanded,
        Gate::OutageWarned,
        Gate::OutageWithdrawn,
    ] {
        let token = Recorded::cited(gate, &page);
        assert_eq!(token.map(|token| token.gate()), Some(gate));
    }
}

/// A citation that names no page proves nothing recorded: no token.
#[test]
fn a_citation_of_no_page_is_no_token() {
    assert_eq!(Recorded::cited(Gate::TurnQueued, &Cause::default()), None);
    let unrooted = Cause {
        stream: String::new(),
        sequence: 4,
    };
    assert_eq!(Recorded::cited(Gate::ClearHanded, &unrooted), None);
}

/// Only a feed's, a clear's and an outage warning's grant pages are cited to a runner: any other gate's right is minted from its own answer, never from a citation.
#[test]
fn no_other_gate_is_cited() {
    let page = Cause::on(
        "ctxloom.sessions",
        "7f3e9d2c-1a4b-4c5d-8e6f-0a1b2c3d4e5f",
        2,
    );
    for gate in [
        Gate::ContextRedelivered,
        Gate::MessagesDelivered,
        Gate::WakeIssued,
        Gate::OneShotHanded,
    ] {
        assert_eq!(Recorded::cited(gate, &page), None, "{gate:?}");
    }
}
