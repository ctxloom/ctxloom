//! A spike: one program on angzarr, to show that the pin carries what the next units need.

angzarr_embedded::include_generated!();

pub mod default_feeder;
pub mod default_run;
pub mod default_run_list;
pub mod default_run_to_worker;
pub mod default_to_run;
pub mod default_worker;

/// The name of the alarm that stops a worker.
pub const STOP: &str = "stop";
