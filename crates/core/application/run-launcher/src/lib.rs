//! The run launcher (Plan step 1b-ii): the runner side of a run in one
//! process.
//!
//! - [`Launcher`]: a `CatchUp` over the pending launches that, for each run
//!   owed a runner whose [`Order`] it holds, drives the engine for one turn
//!   through the `RunnerLauncher` and records the outcome as the run's facts
//!   (attached, turn started, turn completed or failed, exited; or a launch
//!   that never started). It also sweeps what other processes left: a run still owed a runner
//!   whose own lock is free, and a started run whose session's lock is free,
//!   have lost their owner, and are ended `orphaned` (rulings 86, 92, 93).
//!
//! The session home is the launcher's, and nothing else of the session's
//! directory is written (owner ruling 87a): the session's events, in the
//! store, are its record, and its transcript is read from them
//! (`session_index`).

mod error;
mod home;
mod launch;
mod launcher;
mod order;
mod record;
mod redelivered;
mod workspace;

#[cfg(any(test, feature = "test-support"))]
pub use error::diagnostic_samples;
pub use error::{LaunchError, EN_US};
pub use home::{set_up_home, set_up_launch, HomeSetUp, HomeSetup, LaunchSetUp, LaunchSetup};
pub use launch::{
    launch_of, FindProgram, LaunchEngines, LaunchMade, LaunchRequest, NotLaunched, Unprepared,
};
pub use launcher::{
    Launched, Launcher, LostRun, Outcome, PendingEnd, Reaped, Reaper, Released, Releases, Skipped,
    Swept,
};
pub use order::Order;
pub use record::{order_of, spec_of, RecordError, Recording};
pub use redelivered::{
    redelivered_context, redelivered_within, ChangedFragment, ContextChangedOnly,
    ContextRedelivered, ContextTooLong, HOOK_CONTEXT_BUDGET,
};
pub use workspace::{place_workspace, Axis, Placement, Workspace};

/// In-memory ports and a world of the real aggregates, for this crate's tests
/// and the use cases' above it.
#[cfg(any(test, feature = "test-support"))]
pub mod fakes;
