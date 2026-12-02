//! The isolation use cases (S11):
//!
//! - `session worktrees list|purge` ([`Worktrees`]): the scratch checkouts a
//!   session left behind, classified against their session's lock; a purge
//!   removes only what is provably safe, and reports first.
//!
//! The `container` use cases are the composition's (`ctxloom-compose`'s
//! `container_admin`): the only code allowed to name the container engines.

mod error;
mod worktrees;

#[cfg(any(test, feature = "test-support"))]
pub use error::diagnostic_samples;
pub use error::{IsolationError, CATALOGS, EN_US};
pub use worktrees::{classify, Decision, Owner, Report, Row, Verdict, WorktreeUse, Worktrees};

#[cfg(test)]
#[path = "worktrees.test.rs"]
mod worktrees_tests;

#[cfg(test)]
#[path = "error.test.rs"]
mod error_tests;
