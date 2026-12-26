//! The terminal client's way in: how a primary terminal session's engine is
//! fed the messages its run queues. An engine that can be fed in its TUI
//! claims the launch (`TerminalWake::prepare`) and returns the poster the
//! run's client puts each fed message through.

use std::path::Path;
use std::sync::Arc;

use agent_feed_port::{AgentFeed, MessageDelivery};

use crate::Launch;

/// An engine's way to be fed in its terminal by the run's client.
pub trait TerminalWake: Send + Sync {
    /// The deliveries the engine's terminal takes EXACTLY; one it does not
    /// take is lowered to the nearest less urgent kind it does
    /// (`sessions::degraded`), the sender told. A wake is always taken. The
    /// sessions domain's `terminal_deliveries` mirrors this, held to it by the
    /// composition root's test.
    fn deliveries(&self) -> &'static [MessageDelivery] {
        &[MessageDelivery::Wake]
    }

    /// Claims `launch` when it is this engine's terminal and the engine can
    /// be fed in it by the run's client: tells the launch, in the engine's
    /// own way, where the TUI takes a fed message (`rendezvous` is a path
    /// the engine creates once it is listening, which the client waits for),
    /// and returns the poster that puts a message there as the turn it
    /// queues. None, with `launch` untouched, when the launch is not this
    /// engine's or the engine has no such feed.
    ///
    /// Every message to a terminal session with an open run queues a turn,
    /// and only this client delivers it; an engine answering none leaves
    /// that turn undelivered.
    fn prepare(&self, _launch: &mut Launch, _rendezvous: &Path) -> Option<Arc<dyn AgentFeed>> {
        None
    }
}

/// The poster of the first of `engines` that claims `launch`; none when no
/// engine does, and `launch` is then as it was.
pub fn feed_of(
    engines: &[&dyn TerminalWake],
    launch: &mut Launch,
    rendezvous: &Path,
) -> Option<Arc<dyn AgentFeed>> {
    engines
        .iter()
        .find_map(|engine| engine.prepare(launch, rendezvous))
}

#[cfg(test)]
#[path = "wake.test.rs"]
mod tests;
