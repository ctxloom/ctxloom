//! The one way ctxloom puts anything into an agent's LLM (owner ruling
//! 2026-12-04, rule 6: replay never re-feeds an agent's LLM).
//!
//! Every method that reaches an LLM takes a [`Recorded`], the token of
//! `agent-feed-port`, which only a recorded gate fact makes.

use agent_feed_port::Recorded;

use crate::child::{ChildError, ChildMessage, MessageDelivery, Queued};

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
