//! The runner over angzarr: what the run's events cause in the process, and what the process tells its seat.
//!
//! - [`Handling`] is what the reactors share: the agent's body, the facts that its reports become, the texts the feeder
//!   keeps, and what this process has already tried.
//! - [`default_starter`], [`default_feeder`], [`default_stopper`]: reactors that only start work and return. What came of
//!   the work comes back as a fact from the body's own report, so no reactor fails for what an agent does: a failed event
//!   would block every later hand-over of its stream.
//! - [`default_to_seat`]: the policy that reports the run to its seat, in the daemon's process, as facts.
//! - [`RunFacts`]: the body's reports (`Seen`) as facts of the run, each under an id that a repeat reuses.
//! - [`RunnerDoor`]: the agent's door, answered by the daemon through `runner-wire`.
//!
//! [inferred] One run id and one stream root: `ids` holds the only place that makes a root from a name, until the seat's
//! shared function is there.

pub mod ids;

mod desk;
mod door;
mod facts;
mod gather;
mod handling;
mod say;
mod tag;
pub mod tail;

pub mod domain {
    include!(concat!(env!("OUT_DIR"), "/angzarr-policies.domain.rs"));
}
#[allow(
    clippy::too_many_lines,
    clippy::excessive_nesting,
    reason = "the generated adapters of reactors and a policy that follow several events"
)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
}
pub use generated::adapters;
include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));

pub mod default_asker;
pub mod default_clearer;
pub mod default_feeder;
pub mod default_starter;
pub mod default_stopper;
pub mod default_to_seat;

pub use default_to_seat::Names;
pub use default_to_seat::NO_ANSWER;
pub use desk::{Desk, Settled, Unasked};
pub use door::{HookCell, HookSink, RunnerDoor};
pub use facts::{tried_until_recorded, RunFacts, LIMIT_UNTIL};
pub use gather::{Flushes, Gathering, Recording, GATHER_BYTES, GATHER_FOR};
pub use handling::{Handling, Wiring};
pub use say::say;
pub use tag::{as_given, ids_in, AGAIN};
pub use tail::{Held, Tail};

/// The most of a finished turn's text that the seat's copy holds, which is the limit of any text that crosses the bus
/// (`runner_wire::limits`). The run's own record holds it whole.
pub const SEAT_TEXT_LIMIT: usize = runner_wire::limits::TEXT_LIMIT;
