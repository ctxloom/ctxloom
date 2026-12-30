//! The runner on angzarr: what the run's events cause in the process. Each handler's body is a function of its own, so that only the thin
//! outside changes with angzarr.

angzarr_embedded::include_generated!();

pub mod default_to_daemon;

pub use worker_rules::session_of;
