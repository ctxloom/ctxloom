//! Run control: the client's half of the run use case (client boundary, owner
//! ruling 2026-12-03). [`client`] is `run --one-shot` as the daemon's client
//! (U4, T7): the daemon hosts the run, the command prints what it said.
//! [`frontend`] is the interactive session's frontend (U5, T9): the daemon's
//! launch started on the user's terminal, its start and exit reported to the
//! daemon. [`RunControlError`] is why a command's run did not answer, and
//! [`flat_args`] how a diagnostic crosses the wire. The use case itself
//! (`Runs`, which plans, mints, launches) stays in the daemon's
//! `run-application`.

pub mod client;
mod error;
pub mod frontend;
mod request;

#[cfg(any(test, feature = "test-support"))]
pub use error::diagnostic_samples;
pub use error::{EndedBy, HostedEnd, RunControlError, EN_US};
pub use request::{Answer, DistillDue, Done, Ended, OneShot, RunService};
// The notice type `Done` carries, so a client crate can collapse its stale
// notices without depending on library-application.
pub use library_application::Notice;
