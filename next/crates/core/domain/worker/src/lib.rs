//! The worker: the daemon's side of a name that outlives its runs, as an aggregate over the generated interface.
//!
//! The decisions are pure. Whatever one needs beyond the stream's state comes in the command or the fact
//! (see `worker.proto`); nothing reads a setting, a file or a clock.

angzarr_embedded::include_generated!();

mod apply;
mod asks;
mod commands;
mod convert;
pub mod default_worker;
mod facts;
mod titles;

pub use commands::PROMPTS_OFF_SETTING;
pub use facts::{GIVE_UP, RESTART, STOP};
pub use titles::TITLE_RETRY;

#[cfg(test)]
#[path = "alarm.test.rs"]
mod alarm_tests;
#[cfg(test)]
#[path = "asks.test.rs"]
mod asks_tests;
#[cfg(test)]
#[path = "clear.test.rs"]
mod clear_tests;
#[cfg(test)]
#[path = "crash.test.rs"]
mod crash_tests;
#[cfg(test)]
#[path = "mail.test.rs"]
mod mail_tests;
#[cfg(test)]
#[path = "open.test.rs"]
mod open_tests;
#[cfg(test)]
#[path = "order.test.rs"]
mod order_tests;
#[cfg(test)]
#[path = "runs.test.rs"]
mod runs_tests;
#[cfg(test)]
#[path = "stop.test.rs"]
mod stop_tests;
#[cfg(test)]
#[path = "taken.test.rs"]
mod taken_tests;
#[cfg(test)]
mod testing;
#[cfg(test)]
#[path = "title.test.rs"]
mod title_tests;
