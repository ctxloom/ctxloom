//! The seat: the daemon's side of a name that outlives its runs, as an aggregate over the generated interface.
//!
//! The decisions are pure. Whatever one needs beyond the stream's state comes in the command or the fact
//! (see `seat.proto`); nothing reads a setting, a file or a clock.

pub mod wire {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.next.seat.v1.rs"));
}
pub mod words {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.next.words.v1.domain.rs"));
}
#[expect(
    clippy::large_enum_variant,
    reason = "the generated enums hold a Loadout by value in SeatOpened and OpenSeat; they are built once for each seat"
)]
#[allow(
    clippy::too_many_lines,
    reason = "the generated refusals of a seat with a score of commands"
)]
pub mod domain {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.next.seat.v1.domain.rs"));
}
#[allow(
    clippy::too_many_lines,
    reason = "the generated adapter of a component with twelve commands and facts"
)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
}
pub use generated::adapters;
include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));

mod apply;
mod asks;
mod commands;
mod convert;
pub mod default_seat;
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
mod testing;
#[cfg(test)]
#[path = "title.test.rs"]
mod title_tests;
