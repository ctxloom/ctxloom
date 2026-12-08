//! A primary's hooks and what they carry (the terminal wake, owner ruling
//! 2026-11-18; the lean hook RPC, owner budget 2026-11-18: under 20 ms
//! added per hook at p95). A hook asks the daemon ONCE
//! ([`HookContexts::hook_context`], `DeliverHookContext`), which answers
//! from its projections with no round awaited: the session's pending
//! messages of the deliveries the hook delivers, each OFFERED (marked delivered by the
//! hook's ack after it printed them), then what the session is owed (step 10c U13), joined within the
//! one budget (`crate::delivery`).
//!
//! - `turn_start` (claude's UserPromptSubmit) delivers its informs and
//!   wakes; a prompt that IS a wake line (`run_ports::wake_nonce`) redeems
//!   its wake, and is blocked when it delivered nothing (a stale wake: no
//!   model call spent on it); a human's prompt is never blocked;
//! - `post_tool` (PostToolUse) delivers no message: it would be a steer,
//!   and a primary is offered none (a child's messages are its turns). It
//!   carries what the session is owed alone.

use hook_relay::Offered;

use crate::Setup;

/// Why a stale wake line was blocked. DRAFT (2026-11-18).
pub(crate) const STALE_WAKE: &str =
    "ctxloom: a wake with no message waiting for it; nothing was sent to the model";

/// The deliveries a prompt delivers.
pub(crate) const AT_A_PROMPT: &[&str] = &["wake"];

/// What one hook carries, as the daemon answered it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct HookCarried {
    /// The messages offered, then the owed context, joined.
    pub context: String,
    /// The ids of the messages whose elements `context` carries: OFFERED,
    /// not delivered (the daemon marked nothing). The hook acknowledges them
    /// ([`HookContexts::acknowledge`]) after it printed the context.
    pub offered: Vec<String>,
}

/// The daemon did not answer within the hook's bound. Not an answer of
/// "nothing waits": a wake line it was asked about is not redeemed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unanswered;

/// What a live session's hooks carry, THROUGH THE DAEMON, within the
/// hook's bound, as the library reads are.
pub trait HookContexts {
    /// ONE call for the hook `hook` (the engine's native name): the
    /// pending messages of `deliveries` (none: no message), offered (nothing
    /// marked delivered), then what the session is owed, within `budget`
    /// characters. `wake` is the wake the prompt is (empty: none). Nothing
    /// carried (no session named, nothing waiting) is an answer, `Ok` of an
    /// empty [`HookCarried`]; no daemon answering in time is [`Unanswered`]
    /// (nothing offered; owed stays owed).
    fn hook_context(
        &self,
        hook: &str,
        deliveries: &[&str],
        wake: &str,
        budget: usize,
    ) -> Result<HookCarried, Unanswered>;

    /// The ack: `offered` was printed and flushed, so record it delivered
    /// (and redeem its wake). Idempotent on the daemon. Whether the daemon
    /// recorded it; a failure leaves the messages pending, offered again
    /// (a duplicate is tolerated, a loss is not). The default has nothing
    /// to acknowledge.
    fn acknowledge(&self, offered: &Offered) -> bool {
        let _ = offered;
        true
    }
}

impl Setup {
    /// The setup, its hooks carrying what the daemon answers through
    /// `contexts`.
    #[must_use]
    pub fn with_hook_contexts(mut self, contexts: Box<dyn HookContexts>) -> Setup {
        self.hook_contexts = Some(contexts);
        self
    }

    /// What the hook `native` carries: the messages of `deliveries` (with
    /// the wake `wake`) and the owed context, within `budget`; nothing
    /// with no daemon in time ([`Unanswered`]). A setup with no daemon wired
    /// has nothing to ask: nothing carried, answered.
    pub(crate) fn carried(
        &self,
        native: &str,
        deliveries: &[&str],
        wake: &str,
        budget: usize,
    ) -> Result<HookCarried, Unanswered> {
        match self.hook_contexts.as_deref() {
            Some(contexts) => contexts.hook_context(native, deliveries, wake, budget),
            None => Ok(HookCarried::default()),
        }
    }

    /// A prompt's answer: its informs and wakes and its owed context, what
    /// the hook is to acknowledge once it printed them, and whether the
    /// prompt is to be blocked (a wake line with no message offered). A
    /// stale wake (the daemon answered, nothing waits) is still
    /// acknowledged, so it is redeemed; one the daemon did not answer is
    /// not: its wake stays outstanding.
    pub(crate) fn prompt_delivery(
        &self,
        prompt: &str,
        native: &str,
        budget: usize,
    ) -> (String, Offered, bool) {
        let wake = run_ports::wake_nonce(prompt);
        let answered = self.carried(native, AT_A_PROMPT, wake.unwrap_or_default(), budget);
        let redeems = if answered.is_ok() { wake } else { None };
        let carried = answered.unwrap_or_default();
        let block = wake.is_some() && carried.offered.is_empty();
        let offered = Offered {
            ids: carried.offered,
            wake: redeems.unwrap_or_default().to_string(),
        };
        (carried.context, offered, block)
    }

    /// The ack of an answer's `offered`, once its stdout is printed and
    /// flushed (nothing to acknowledge, nothing asked). Whether it was
    /// recorded.
    pub fn acknowledge(&self, offered: &Offered) -> bool {
        if offered.is_empty() {
            return true;
        }
        self.hook_contexts
            .as_deref()
            .is_none_or(|contexts| contexts.acknowledge(offered))
    }
}

#[cfg(test)]
#[path = "hooks_wake.test.rs"]
mod tests;
