//! The policy that sets and cancels the seat's alarms.

pub mod domain {
    include!(concat!(env!("OUT_DIR"), "/angzarr-policies.domain.rs"));
}
#[allow(
    clippy::too_many_lines,
    reason = "the generated adapter of a policy that follows eight events"
)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
}
pub use generated::adapters;
include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));

pub mod default_seat_alarms;
