//! The runner on angzarr: what the run's events cause in the process. Each handler's body is a function of its own, so that only the thin
//! outside changes with angzarr.

angzarr_embedded::include_generated!();

pub mod default_agent_driver;
pub mod default_to_daemon;

mod desk;
mod driving;
mod facts;
mod stamped;

pub use desk::{AskTime, Desk, Settled, Unasked};
pub use driving::{way_of, Driving, DrivingSetting, Held, Holds, Judged, Reading, Readout};
pub use facts::{timestamp, Facts, GuidanceAsk};
pub use stamped::Stamped;
pub use worker_rules::session_of;
