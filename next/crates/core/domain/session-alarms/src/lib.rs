//! The policy that sets the session's alarms.

angzarr_embedded::include_generated!();

pub mod default_session_alarms;

/// The names of the session's alarms, as `session::alarm` takes them.
pub const RUNNER: &str = "runner";
pub const RESTART: &str = "restart";
pub const TITLE: &str = "title";
