//! Pure rules of a seat: the queue of waiting messages, what a cut turn leaves unanswered, growing waits, give-up; no I/O, no clock.

mod at;
mod way;

pub use at::At;
pub use way::{lowered, MessageId, Way};
