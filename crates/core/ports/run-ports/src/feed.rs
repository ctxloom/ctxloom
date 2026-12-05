//! The one way ctxloom puts anything into an agent's LLM (owner ruling
//! 2026-12-04, rule 6: replay never re-feeds an agent's LLM).
//!
//! An agent's context is lossy, cannot be rebuilt, and every input costs
//! tokens, so each input is an at-most-once side effect, and only a fact
//! recorded for it first, through the coordinator, lets it happen. This
//! port is where that is made structural: every method that reaches an LLM
//! takes a [`Recorded`], and a `Recorded` cannot be built any other way than
//! from an answer that recorded the gate fact (never a DUPLICATE), or by the
//! one named exception, [`Recorded::ungated`], which names the gap that
//! leaves a site without a record.

use angzarr_embedded::v1::DeliveryOutcome;

use crate::child::{ChildError, ChildMessage, MessageDelivery, Queued};

/// The fact an input is gated by (the table of design 6.13.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// `ContextRedelivered`, keyed by the positions it covers.
    ContextRedelivered,
    /// `WakeIssued`, keyed `wake:<session>:<nonce>`.
    WakeIssued,
    /// `TurnQueued` on the run's stream, keyed `deliver:<trigger>`.
    TurnQueued,
}

/// A feed that has no record first: a gap of the design (6.13.7) whose fix is
/// a later unit, which deletes its variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gap {
    /// R1: a clear is handed with no `ClearHanded` fact before it, so a
    /// restart hands it again.
    ClearNotRecorded,
}

/// How a [`Recorded`] came to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Basis {
    /// The coordinator answered that it recorded the gate's fact.
    Answered(Gate),
    /// The gate's fact is on the plan's folded state, which is what made the
    /// step due, and no answer for it is in hand (the turn's queueing is a
    /// step before its feed).
    Folded(Gate),
    /// Nothing recorded it: the named gap.
    Ungated(Gap),
}

/// The right to feed an agent's LLM once: what the coordinator answered when
/// the gate's fact was recorded. It is spent by the feed (no `Clone`), and
/// there is no public way to make one but the constructors below.
///
/// ```compile_fail
/// use run_ports::{Basis, Gate, Recorded};
/// let _ = Recorded { basis: Basis::Answered(Gate::WakeIssued) };
/// ```
///
/// ```compile_fail
/// let _ = run_ports::Recorded::default();
/// ```
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a Recorded is the right to feed once"]
pub struct Recorded {
    basis: Basis,
}

impl Recorded {
    /// The token for `gate`'s fact, from the coordinator's `outcome` for it.
    /// Only `Applied` is a first recording; a DUPLICATE (and anything that
    /// recorded nothing) is none: do nothing.
    pub fn answered(gate: Gate, outcome: DeliveryOutcome) -> Option<Recorded> {
        (outcome == DeliveryOutcome::Applied).then_some(Recorded {
            basis: Basis::Answered(gate),
        })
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

    /// The token for a step whose `gate` fact the plan read folded (no
    /// answer is in hand).
    pub fn folded(gate: Gate) -> Recorded {
        Recorded {
            basis: Basis::Folded(gate),
        }
    }

    /// The token for a feed nothing records first: it names `gap`, so every
    /// such site is found by it, and fixing the gap deletes the variant.
    pub fn ungated(gap: Gap) -> Recorded {
        Recorded {
            basis: Basis::Ungated(gap),
        }
    }

    /// How it was built.
    pub fn basis(&self) -> Basis {
        self.basis
    }
}

/// What an agent's LLM is fed through: a hosted child's conversation, a
/// terminal session's messaging socket, an engine's hook context. A medium
/// implements the inputs it takes; the rest refuse.
pub trait AgentFeed: Send + Sync {
    /// Send `message` into the child's conversation with `delivery`.
    fn send(
        &self,
        recorded: Recorded,
        message: ChildMessage,
        delivery: MessageDelivery,
    ) -> Result<Queued, ChildError> {
        let _ = (recorded, message, delivery);
        Err(ChildError::Closed)
    }

    /// Clear the child's conversation: now when idle, else after the turn in
    /// flight and whatever waits for it.
    fn clear(&self, recorded: Recorded) -> Result<Queued, ChildError> {
        let _ = recorded;
        Err(ChildError::Closed)
    }

    /// Post a wake `line` where the engine takes input from outside (claude's
    /// messaging socket). A failure is said, never a token.
    fn post_wake(&self, recorded: Recorded, line: &str) -> Result<(), String> {
        let _ = (recorded, line);
        Err("this feed posts no wake".to_string())
    }

    /// Whether the engine can carry a context at its native hook `hook`. A
    /// question, not a feed: it takes no token, so a session that cannot be
    /// handed it here stays owed with nothing recorded.
    fn carries_context(&self, hook: &str) -> bool {
        let _ = hook;
        false
    }

    /// `context` as the engine hands it at `hook`: the text the hook's answer
    /// carries into the LLM. None where it does not [carry](Self::carries_context)
    /// it.
    fn hand_context(&self, recorded: Recorded, hook: &str, context: &str) -> Option<String> {
        let _ = (recorded, hook, context);
        None
    }
}

/// A medium that feeds nothing: every method is the trait's refusal.
pub struct NoFeed;

impl AgentFeed for NoFeed {}

#[cfg(test)]
#[path = "feed.test.rs"]
mod tests;
