//! Rule 6's token (owner ruling 2026-12-04) from the coordinator's answer to a
//! gate's fact: the one place an angzarr delivery outcome becomes the right to
//! feed an agent's LLM, for every caller that records a gate's fact.

use agent_feed_port::{Gate, Recorded};
use angzarr_embedded::v1::DeliveryOutcome;

/// The token for `gate`'s fact, from the coordinator's `outcome` for it. Only
/// `Applied` is a first recording; a DUPLICATE (and anything that recorded
/// nothing) is none: do nothing.
pub fn answered(gate: Gate, outcome: DeliveryOutcome) -> Option<Recorded> {
    Recorded::applied(gate, outcome == DeliveryOutcome::Applied)
}

#[cfg(test)]
#[path = "feed_token.test.rs"]
mod tests;
