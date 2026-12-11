//! The answer of `hook <engine> execute <name>`.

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
}

#[cfg(test)]
#[path = "answer.test.rs"]
mod tests;
