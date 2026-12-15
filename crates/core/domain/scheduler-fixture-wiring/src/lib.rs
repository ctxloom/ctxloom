//! The test-only dummy's policies towards the scheduler, in a wiring crate of their own: the
//! dummy (`scheduler-fixture`) and the scheduler are crates that depend on neither, so the
//! policies each way between them are generated alone (`angzarr_build::policies`) and
//! implemented here. Production's `ctxloom-policies` does not depend on the fixture; a test
//! that runs the scheduler end to end registers this crate's [`register`].

/// The wiring layer: each policy's interface, its sends and its refusal choices.
pub mod domain {
    include!(concat!(env!("OUT_DIR"), "/angzarr-policies.domain.rs"));
}
include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
mod default_arms_deadline_policy {
    pub(crate) use crate::arms_deadline::ArmsDeadline as DefaultArmsDeadlinePolicy;
}
mod default_scheduler_dummy_delivery_policy {
    pub(crate) use crate::delivery::DummyDelivery as DefaultSchedulerDummyDeliveryPolicy;
}
include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));

/// Registers the dummy's arming policy alone, without its delivery: what a process that fired an
/// alarm and died before delivering it ran with, for a test of the resume that delivers it.
pub fn register_arming(
    registry: &mut angzarr_embedded::Registry,
) -> Result<(), angzarr_embedded::Misconfigured> {
    register_arms_deadline_policy::<crate::default_arms_deadline_policy::DefaultArmsDeadlinePolicy>(
        registry,
        Default::default(),
    )
}

mod arms_deadline;
mod bugs;
mod delivery;

pub use bugs::EN_US;
