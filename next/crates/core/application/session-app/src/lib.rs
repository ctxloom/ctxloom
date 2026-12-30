//! The daemon's side of the session: policies, each in a file of its own, each body in a function, so that only the thin outside changes
//! with angzarr.

angzarr_embedded::include_generated!();

pub mod default_runner_processes;
pub mod default_start_maker;
pub mod default_stop_to_run;
pub mod default_to_run;
pub mod default_to_worker;
pub mod keys;
pub mod making;
pub mod runners;

pub use keys::{RunKeys, TakesBack};
pub use making::{Admission, Making, Refused, StartMaking};
pub use runners::{NoRunners, RunnerHost, RunnerStart, Runners};

use angzarr_embedded::v1::Uuid;

/// The root of the stream of the run `name`: the one place that makes it, from the id the event carries.
pub(crate) fn run_root(name: &str) -> Uuid {
    Uuid::from_bytes(worker_rules::run_root(name))
}
