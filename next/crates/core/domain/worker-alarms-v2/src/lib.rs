//! The policy that sets the worker's alarms.

angzarr_embedded::include_generated!();

pub mod default_worker_alarms_v2;

/// The alarm of a close, as `worker::alarm` takes it; and the beginning of the alarm of a question for the host.
pub const CLOSE: &str = "close";
pub const PERSON: &str = "person:";
