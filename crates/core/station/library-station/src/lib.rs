//! The shared layer of a library station: the process on the machine whose
//! files a library write touches does its file I/O through this crate and
//! records what it did. A station is the daemon today, called in process;
//! the CLI and the runner are the same layer in their own processes.
//!
//! The write pipeline has two halves:
//! - the INTENT half: a plan shaped into the one step it is ([`writes`]),
//!   its command, and the step recorded done;
//! - the FILE-STEP AND OBSERVE half: the plan on the files, the step made by
//!   its atomic operation, and the tree read back.
//!
//! This crate depends on neither the runner (`runner-core`) nor the site
//! station's janitor duties (`just lint-arch`).

pub mod writes;

#[cfg(test)]
#[path = "fakes.test.rs"]
mod fakes;
