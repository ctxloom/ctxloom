//! The shared layer of a library station: the process on the machine whose
//! files a library write touches does its file I/O through this crate and
//! records what it did. A station is the daemon today, called in process;
//! the CLI and the runner are the same layer in their own processes.
//!
//! The write pipeline has two halves:
//! - the INTENT half: a plan shaped into the one step it is ([`writes`]),
//!   its command, and the step recorded done;
//! - the FILE-STEP AND OBSERVE half: the plan on the files, the step made by
//!   its atomic operation, and the tree read back ([`Observations`]).
//!
//! This crate depends on neither the runner (`runner-core`) nor the site
//! station's janitor duties (`just lint-arch`).

mod answered;
mod error;
mod foreign;
mod notice;
mod observe;
mod pipeline;
mod plan;
mod pull;
mod recording;
mod write;
pub mod writes;

pub use answered::{answered_before, done_before, export_source, Wrote};
pub use error::StationError;
pub use foreign::{
    after_step, files_of, removal, sequence_of, step_path as foreign_step_path, ForeignPut,
};
#[cfg(any(test, feature = "test-support"))]
pub use notice::diagnostic_samples;
pub use notice::{StationNotice, EN_US};
pub use observe::{
    listed_as_held, CheckoutHarps, Clock, Observations, Observed, Observers, ReadError, Site, Trees,
};
pub use pipeline::{
    landing_of, not_made, planned_on, request_bytes, step_path, trashed_notice, Landing, Made,
    Pipeline,
};
pub use plan::{
    outside_of, planned, tree_holding, write_outside, LibraryAccess, Outside, Planned, Reading,
};
pub use pull::{pull_sequence, tree_points, DepsTree, PullParts, PullPlan};
pub use recording::Recording;
pub use write::{notice_of, station_notice, write, WriteAsk, WriteSite};

#[cfg(test)]
#[path = "fakes.test.rs"]
mod fakes;
