//! The session runner's process (session-runner design, step R4; ruling D7:
//! a hidden verb of the ctxloom binary): it dials the daemon that spawned
//! it, attaches with its bootstrap token, is handed its launch context,
//! starts the engine and drives it through runner-core's machine, and
//! records what the engine says through its own `Record`.

mod up;

pub use up::record_of;
