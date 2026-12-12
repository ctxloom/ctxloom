//! The run use case (Plan step 1b-ii): `run --one-shot`.
//!
//! [`Runs::one_shot`] plans the run with the library (the default agent's
//! context, or the profile's), mints the session, enqueues the run, has the
//! launcher drive the engine for one turn and the recorder write the session's
//! directory, and answers with the engine's reply. [`Runs::interactive`] is the
//! human's `run` (Plan step 3): the same plan and launch with her terminal
//! given to the engine. A saved session's resume and the dry run are not here:
//! the library answers the last, and the other arrives with its step.
//! [`hosted_child`] is how the user daemon plans and judges a child it hosts,
//! the same way a one-shot child is (D18, rulings 53, 73e). `run --one-shot`
//! as the daemon's client lives in `run-control`, the client's crate (client boundary, owner ruling 2026-12-03): the daemon hosts
//! the run (`Runs::one_shot` in its process), the command prints what it said.

mod credential;
mod error;
mod hosted;
mod loadout;
mod one_shot;
mod settings_log;
mod wire;

pub use credential::{credential_evidence, links_on, share_login};
#[cfg(any(test, feature = "test-support"))]
pub use error::diagnostic_samples;
pub use error::{RunError, EN_US};
pub use hosted::{
    hosted_child, Gather, Gathered, HostedChild, LaunchRunner, Launched, Owed, RecordRefusal,
    Spawn, LAUNCH_FAILED,
};
pub use loadout::{loadout_of_plan, LoadoutSource, Snapshot};
pub use one_shot::{launch_notices, Core, Done, Parts, Place, Placement, Planner, Runs, Telling};
pub use wire::diagnosis_of;
