//! The seam of the tests: a clock a scenario moves, for every process of a test home, and the named moments at which a
//! scenario holds or kills a process.
//!
//! A dev-dependency of the parts it tests; in a program only behind that program's own `test-support` feature. Processes find each
//! other through named pipes under the test home, so a sleeper sleeps until it is written to and nothing polls at an
//! interval. A process opens both ends of the pipe it owns, so a pipe whose owner has died has no reader and is known stale.

// The programs' own crates go through a file system and a clock given to them; this crate is what a test gives instead, and
// a test home is shared by processes through its files.
#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a test home is files, threads and processes, and this crate is in no program's normal build"
)]

mod clock;
mod moments;
mod names;
pub mod pipes;

pub use clock::SharedClock;
pub use moments::TestMoments;
pub use names::TestNames;

/// The variable that tells a program of a test where its test home is, for `SharedClock::open` and `TestMoments::open`.
pub const TEST_HOME_VARIABLE: &str = "CTXLOOM_NEXT_TEST_HOME";

/// The variable that tells a program of a test home which nats-server to run as the bus: the one the test fetched, not one that
/// sits beside the program.
pub const NATS_SERVER_VARIABLE: &str = "CTXLOOM_NEXT_NATS_SERVER";

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;

/// Whether the stand-in agent of `worker` in the test home at `home` poses as a program that waits out a usage limit: its config
/// there says so. A test names the kind of program, since the stand-in is told by the same variable as the real one.
pub fn stand_in_waits_out_limit(home: &std::path::Path, worker: &str) -> bool {
    std::fs::read_to_string(home.join("agents").join(worker).join("config.json"))
        .is_ok_and(|text| text.replace(' ', "").contains("\"waits_out_limit\":true"))
}

/// The file of a test home that names the protocol version that the processes started there from now on speak. A process reads it
/// once, as it starts; one that is running goes on with the version it began with, which is how a daemon of another version
/// is put beside the runners of an older one.
pub const PROTOCOL_FILE: &str = "protocol";

/// The protocol version that a test home names, if it names one.
pub fn protocol_of(home: &std::path::Path) -> Option<u32> {
    std::fs::read_to_string(home.join(PROTOCOL_FILE))
        .ok()
        .and_then(|text| text.trim().parse().ok())
}
