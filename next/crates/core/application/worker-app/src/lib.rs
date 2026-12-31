//! The daemon's side of the worker: policies, each in a file of its own, each body in a function, so that only the thin outside changes
//! with angzarr.

angzarr_embedded::include_generated!();

pub mod default_family;
pub mod default_messages_to_run;
pub mod default_to_session;
pub mod default_worker_files;
pub mod files;
pub mod library_changes;

#[cfg(test)]
#[path = "refusals.test.rs"]
mod refusals;

pub use files::{Ended, Files, HostFiles, NoFiles, NoTree, Tree, Written};
