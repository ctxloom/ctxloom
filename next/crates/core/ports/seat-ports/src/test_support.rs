//! The seam of the tests: a clock a scenario moves, for every process of a test home, and the named moments at which a
//! scenario holds or kills a process.
//!
//! Everything here is behind the feature `test-support`, so a build without it has none of this code. Processes find each
//! other through named pipes under the test home, so a sleeper sleeps until it is written to and nothing polls at an
//! interval. A process opens both ends of the pipe it owns, so a pipe whose owner has died has no reader and is known stale.

// The core touches no file, thread or process; this module is the one place in the crate that does, since a test home is
// shared through files, and it is not in the real program (the feature is off there).
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the test seam is the files, threads and processes of a test home, behind test-support"
)]

mod clock;
mod moments;
mod pipes;

pub use clock::SharedClock;
pub use moments::TestMoments;

/// The variable that tells a program of a test where its test home is, for `SharedClock::open` and `TestMoments::open`.
pub const TEST_HOME_VARIABLE: &str = "CTXLOOM_NEXT_TEST_HOME";

#[cfg(test)]
#[path = "test_support.test.rs"]
mod tests;
