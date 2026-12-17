//! What a primary's hooks carry (the lean hook RPC, owner budget 2026-11-18:
//! under 20 ms added per hook at p95). A hook asks the daemon ONCE
//! ([`HookContexts::hook_context`], `DeliverHookContext`), which answers from
//! its projections with no round awaited: the outbox-clear line a prompt's
//! hook says, then what the session is owed (step 10c U13), joined within the
//! one budget (`crate::delivery`). A hook carries no message: a message
//! reaches its session through its run's feed.
//!
//! - `turn_start` (claude's UserPromptSubmit) is a prompt's hook: it carries
//!   the outbox-clear line and what the session is owed. It is never blocked;
//! - `post_tool` (PostToolUse) carries what the session is owed alone.

use crate::Setup;

/// What one hook carries, as the daemon answered it.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct HookCarried {
    /// The outbox-clear line and the owed context, joined.
    pub context: String,
}

/// The daemon did not answer within the hook's bound. Not an answer of
/// "nothing is owed".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unanswered;

/// What a live session's hooks carry, THROUGH THE DAEMON, within the
/// hook's bound, as the library reads are.
pub trait HookContexts {
    /// ONE call for the hook `hook` (the engine's native name): the outbox
    /// line when it is a prompt's hook (`prompt`), then what the session is
    /// owed, within `budget` characters. Nothing carried (no session named,
    /// nothing owed) is an answer, `Ok` of an empty [`HookCarried`]; no
    /// daemon answering in time is [`Unanswered`] (nothing carried; owed
    /// stays owed).
    fn hook_context(
        &self,
        hook: &str,
        prompt: bool,
        budget: usize,
    ) -> Result<HookCarried, Unanswered>;
}

impl Setup {
    /// The setup, its hooks carrying what the daemon answers through
    /// `contexts`.
    #[must_use]
    pub fn with_hook_contexts(mut self, contexts: Box<dyn HookContexts>) -> Setup {
        self.hook_contexts = Some(contexts);
        self
    }

    /// What the hook `native` carries (a prompt's when `prompt`): the owed
    /// context within `budget`; nothing with no daemon in time
    /// ([`Unanswered`]). A setup with no daemon wired has nothing to ask:
    /// nothing carried, answered.
    pub(crate) fn carried(
        &self,
        native: &str,
        prompt: bool,
        budget: usize,
    ) -> Result<HookCarried, Unanswered> {
        match self.hook_contexts.as_deref() {
            Some(contexts) => contexts.hook_context(native, prompt, budget),
            None => Ok(HookCarried::default()),
        }
    }
}

#[cfg(test)]
#[path = "hook_context.test.rs"]
mod tests;
