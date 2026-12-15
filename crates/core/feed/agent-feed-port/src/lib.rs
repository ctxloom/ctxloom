//! Rule 6's token (owner rulings 2026-12-04 and 2026-12-05, D25): replay
//! never re-feeds an agent's LLM.
//!
//! An agent's context is lossy, cannot be rebuilt, and every input costs
//! tokens, so each input is an at-most-once side effect, and only a fact
//! recorded for it first, through the coordinator, lets it happen. The token
//! is [`Recorded`], and it cannot be built any other way than from an answer
//! that recorded the gate fact (never a DUPLICATE), or, for the one input
//! whose gate fact is recorded a step before its feed, from the buffered
//! entry that fact left ([`Recorded::pending`]): a turn recorded (`TurnQueued`)
//! and not yet recorded fed (`TurnFed`) is fed from the pending-messages
//! buffer, the fed record recorded before the feed, so the input is at-most-once
//! (a daemon killed between the two never feeds it twice; the model of the
//! buffer gives it back to the session's next run if its run ends before the
//! engine takes it). Only the daemon's feed
//! module may call `pending`; `just lint-feed-pending` refuses it anywhere
//! else, tests included.
//!
//! This is a crate of its own so that rule 6 is a gate: `arch-rules.toml`
//! lists the crates that may depend on it, and `just lint-arch` refuses any
//! other, so no crate can mint or take the token unseen. The port that spends
//! it (`run_ports::AgentFeed`) stays with the child types its methods carry.

use angzarr_embedded::v1::DeliveryOutcome;
mod feed;

pub use feed::{
    AgentFeed, Cause, ChildMessage, Clearing, FeedError, MessageDelivery, NoFeed, Queued, Queueing,
    Unsent,
};

/// The fact an input is gated by (the table of design 6.13.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// `ContextRedelivered`, keyed by the positions it covers.
    ContextRedelivered,
    /// `MessagesDelivered` on the session's stream (a hook's delivery of
    /// its pending messages into its engine's context), keyed
    /// `handed:<session>:<epoch>:<nonce>:<ids>` (`sessions::hook_delivery_key`).
    MessagesDelivered,
    /// `WakeIssued`, keyed `wake:<session>:<nonce>`.
    WakeIssued,
    /// `TurnQueued` on the run's stream, keyed `send:<trigger>`.
    TurnQueued,
    /// `ClearHanded` on the child's session stream, keyed
    /// `clear-handed:<session>:<clear_id>`.
    ClearHanded,
    /// `OneShotHanded`: on the titled session's stream, keyed
    /// `title-run:<session>:<retitle>:<attempt>`, or on a distill-run's own
    /// stream, keyed `distill-run:<request_id>`. Ctxloom's own one-shot LLM
    /// calls (the titler, the distiller) launch behind it.
    OneShotHanded,
    /// `OutageWarnGranted` on the run's stream, keyed
    /// `outage-warn:<run>:<attach ordinal>`: the daemon records it at each
    /// attach, while it is up, so the runner can warn its engine when the
    /// daemon is not (a record needs the daemon, a warning is needed when it
    /// is gone). The grant's page is the proof the runner spends once.
    OutageWarned,
    /// `OutageWarnWithdrawn` on the run's stream, keyed
    /// `outage-back:<run>:<attach ordinal>`: the daemon records it at a
    /// re-attach after an outage that warned the engine, so the engine is
    /// told the daemon is back once.
    OutageWithdrawn,
}

/// The right to feed an agent's LLM once: what the coordinator answered when
/// the gate's fact was recorded, or a buffered entry of a fact so recorded.
/// It is spent by the feed (no `Clone`), and there is no public way to make
/// one but the constructors below.
///
/// ```compile_fail
/// use agent_feed_port::{Gate, Recorded};
/// let _ = Recorded { gate: Gate::WakeIssued };
/// ```
///
/// ```compile_fail
/// let _ = agent_feed_port::Recorded::default();
/// ```
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a Recorded is the right to feed once"]
pub struct Recorded {
    gate: Gate,
}

impl Recorded {
    /// The token for `gate`'s fact, from the coordinator's `outcome` for it.
    /// Only `Applied` is a first recording; a DUPLICATE (and anything that
    /// recorded nothing) is none: do nothing.
    pub fn answered(gate: Gate, outcome: DeliveryOutcome) -> Option<Recorded> {
        (outcome == DeliveryOutcome::Applied).then_some(Recorded { gate })
    }

    /// The token for `gate`'s fact, from a daemon's answer as the clients
    /// give it: whether the write was applied (not a DUPLICATE).
    pub fn applied(gate: Gate, applied: bool) -> Option<Recorded> {
        let outcome = match applied {
            true => DeliveryOutcome::Applied,
            false => DeliveryOutcome::Duplicate,
        };
        Recorded::answered(gate, outcome)
    }

    /// The token of a buffered entry: a `TurnQueued` (or `MessagesJoined`) the
    /// pending-messages buffer holds and no `TurnFed` has dropped. The entry
    /// exists only because the fact was recorded, which is the proof; it is
    /// the one sanctioned token not minted from an answer, and only the
    /// daemon's feed module takes it (a lint refuses any other call).
    pub fn pending() -> Recorded {
        Recorded {
            gate: Gate::TurnQueued,
        }
    }

    /// The token a runner holds for `gate`'s fact, from the recorded page
    /// the daemon cited when it told the runner to act (design D12 (i)): a
    /// `TurnQueued` for a feed, a `ClearHanded` for a clear, an
    /// `OutageWarned` for the grant of one outage warning, an
    /// `OutageWithdrawn` for its withdrawal. The daemon
    /// recorded that page before it sent the order, and the runner acts on
    /// each cause once, so the citation is the proof. None for a cause that
    /// names no page, and for any other gate. Only the runner's engine feed
    /// takes it; `just lint-feed-cited` refuses it anywhere else.
    pub fn cited(gate: Gate, cause: &Cause) -> Option<Recorded> {
        let citable = matches!(
            gate,
            Gate::TurnQueued | Gate::ClearHanded | Gate::OutageWarned | Gate::OutageWithdrawn
        );
        (citable && !cause.stream.is_empty()).then_some(Recorded { gate })
    }

    /// The gate whose fact it is the right for.
    pub fn gate(&self) -> Gate {
        self.gate
    }
}

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    vec![
        Box::new(FeedError::Closed),
        Box::new(FeedError::DeliveryUnsupported { delivery: "urgent" }),
        Box::new(FeedError::Io {
            ext_err_txt: "Broken pipe (os error 32)".to_string(),
        }),
        Box::new(FeedError::RunnerDetached {
            run: "5f0c7a52-3333-5333-8333-000000000003".to_string(),
        }),
        Box::new(FeedError::RunnerBacklogged {
            run: "5f0c7a52-3333-5333-8333-000000000003".to_string(),
        }),
    ]
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
