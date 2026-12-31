//! The scenarios of the new daemon and runner, and the stand-in agent program.
//!
//! Test code only: it reads files, starts processes and reads the environment, as `worker-test-support` does, and is in no
//! program's normal build.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test crate: its files, threads, processes and environment are the test's own"
)]

pub mod agent_handle;
pub mod driver;
pub mod groups;
pub mod library_fixture;
pub mod parser;
pub mod places;
pub mod reasons;
pub mod runner;
pub mod said;
pub mod sentences;
pub mod stand_in;
pub mod world;
