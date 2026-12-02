//! The isolation axes: the vocabulary of a run's two axes and the pure
//! decision of what a run is granted.
//!
//! Two axes: the workspace (`none | worktree`) and the runtime
//! (`host | container-rootless | container-rootful`). [`decide`] turns what
//! is demanded and what this machine offers into a [`Plan`], or a fatal
//! [`Finding`] (exit 49). The rules:
//!
//! - a container that cannot be served with the DEMANDED ownership is
//!   refused: no flag rescues it, and an ownership mismatch is never a
//!   substitution of the other mode;
//! - a container is never dropped to the host;
//! - runtimes rank host < container-rootful < container-rootless
//!   ([`Runtime::rank`], [`no_less_contained`]); the workspace axis does not.

mod axes;
mod finding;
mod table;

pub use axes::{no_less_contained, Ownership, Runtime, Workspace};
#[cfg(any(test, feature = "test-support"))]
pub use finding::diagnostic_samples;
pub use finding::{Finding, Unknown, EN_US};
pub use table::{decide, Demand, Facts, Plan};

#[cfg(test)]
#[path = "axes.test.rs"]
mod axes_tests;

#[cfg(test)]
#[path = "finding.test.rs"]
mod finding_tests;

#[cfg(test)]
#[path = "table.test.rs"]
mod table_tests;
