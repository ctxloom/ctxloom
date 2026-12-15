//! The runner's ports: what the composition implements around the machine.

use std::time::Duration;

use run_ports::{ChildError, Launch};

use crate::fact::{Cause, Message, Queued, Up};

/// The one engine process a runner supervises. Its observations come back
/// through [`crate::Runner::observe`]; a write that fails shows there as the
/// engine's exit.
pub trait Engine {
    /// Start `launch`; with `resume`, continue that native conversation. The
    /// started process's id.
    fn start(&mut self, launch: &Launch, resume: Option<&str>) -> Result<u32, ChildError>;

    /// Give the engine `message` of the turn the recorded page `cause`
    /// queued, as its delivery says: the page is the right to feed it (design
    /// D12 (i)). A user-facing engine is woken and told it through its prompt
    /// hook. How the engine took it, or why it would not (a diagnostic's code).
    fn tell(&mut self, cause: &Cause, message: &Message) -> Result<Queued, String>;

    /// Give the engine the outage's warning `message`, under `grant`, the
    /// page of the grant the daemon recorded at the attach (it cannot be
    /// recorded when the warning is due: the daemon is gone).
    fn warn(&mut self, grant: &Cause, message: &Message) -> Result<Queued, String>;

    /// Tell the engine the daemon is back, withdrawing the warning, under
    /// `grant`, the page of the withdrawal the daemon recorded at the
    /// re-attach.
    fn withdraw(&mut self, grant: &Cause, message: &Message) -> Result<Queued, String>;

    /// Close the engine's input, so it exits after the turn in flight.
    fn close_input(&mut self);

    /// Cut the turn in flight, as the recorded page `cause` asked; the
    /// engine lives.
    fn interrupt(&mut self, cause: &Cause);

    /// Clear the engine's conversation, as the clear `clear_id` the page
    /// `cause` recorded handed.
    fn clear(&mut self, clear_id: &str, cause: &Cause);

    /// End the engine gracefully: interrupt, close its input, wait, stop it.
    fn end(&mut self);

    /// Kill the engine's whole process tree.
    fn kill(&mut self);
}

/// The runner's link to the daemon, used only while it is up.
pub trait Link {
    fn send(&mut self, up: Up);
}

/// A monotonic clock: how long since some fixed instant of its own. The
/// runner's timers read it; a test's is a fake it moves.
pub trait Clock {
    fn now(&self) -> Duration;
}
