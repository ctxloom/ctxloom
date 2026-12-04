//! The answer of `hook <engine> execute <name>` and what it offered.

use surface_ports::HookEvent;

/// What `hook <engine> execute <name>` answers: the engine's stdout, and what
/// else the caller is to do with the event (the driving edge records what it
/// observed, a session start's bind among it, and warns of a session with no
/// harp).
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct HookAnswer {
    /// The engine's wire answer, one JSON line (empty for silence).
    pub stdout: String,
    /// A session start fired with no usable harp: nothing truthful to emit.
    pub harp_missing: bool,
    /// The event the codec decoded, for the
    /// caller that records it. `None` for an answer made without one.
    pub event: Option<HookEvent>,
    /// What to acknowledge to the daemon once `stdout` is printed and
    /// flushed (message delivery, 2026-11-19); empty: nothing.
    pub offered: Offered,
}

/// What a hook has to acknowledge once its answer is printed and flushed
/// (message delivery, owner 2026-11-19: at-least-once, never marked
/// delivered before it has been). The engine gives no acknowledgement of
/// its own, so "printed and flushed" is the best proof of delivery there
/// is; a hook that dies before the ack leaves the messages pending, offered
/// again.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Offered {
    /// The ids the printed context carries.
    pub ids: Vec<String>,
    /// The wake the prompt was; empty: none.
    pub wake: String,
}

impl Offered {
    /// Whether there is nothing to acknowledge.
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty() && self.wake.is_empty()
    }
}

#[cfg(test)]
#[path = "answer.test.rs"]
mod tests;
