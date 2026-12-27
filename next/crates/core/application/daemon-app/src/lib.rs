//! The daemon on angzarr: the policies that carry the seat's wishes to its run, the reactors that start the work of the outside
//! world, and the doors to the seat (the person's and the runner's).

pub mod domain {
    include!(concat!(env!("OUT_DIR"), "/angzarr-policies.domain.rs"));
}
#[allow(
    clippy::too_many_lines,
    reason = "the generated adapters of the daemon's policies and reactors"
)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
}
pub use generated::adapters;
include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));

pub mod answerer;
pub mod core;
pub mod default_close_tree;
pub mod default_end_by_force;
pub mod default_note_end;
pub mod default_post_to_run;
pub mod default_start_runner;
pub mod default_stop_to_run;
pub mod default_watch_runner;
mod facts;
pub mod keeper;
pub mod ports;
pub mod shop;
pub mod work;

pub use facts::SeatFacts;
