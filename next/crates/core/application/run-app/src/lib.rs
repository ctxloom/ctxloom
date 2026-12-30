//! The runner on angzarr: what the run's events cause in the process. Each handler's body is a function of its own, so that only the thin
//! outside changes with angzarr.

angzarr_embedded::include_generated!();

pub mod default_agent_driver;
pub mod default_to_daemon;

mod desk;
mod driving;
mod facts;

pub use desk::{Desk, Settled, Unasked};
pub use driving::{way_of, Driving, Hold, Setting};
pub use facts::{timestamp, Facts};

/// The session a run belongs to: its name without the run's number (`brisk-copper-moth.2.1` is of `brisk-copper-moth.2`, `call-1.1` of
/// `call-1`). The events say the run and nothing else, and a policy sees the event alone.
pub fn session_of(run: &str) -> &str {
    run.rsplit_once('.').map_or(run, |(session, _)| session)
}
