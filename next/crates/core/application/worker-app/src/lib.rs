//! The daemon's side of the worker: policies, each in a file of its own, each body in a function, so that only the thin outside changes
//! with angzarr.

angzarr_embedded::include_generated!();

pub mod default_family;
pub mod default_to_session;
