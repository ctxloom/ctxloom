//! The hook relay's vocabulary (client boundary, owner ruling 2026-12-03): what
//! `hook <engine> execute` answers its engine ([`HookAnswer`], [`Offered`]),
//! what the recording of the hook's observations did not record
//! ([`Recording`], [`Unrecorded`], [`NotRecorded`]). The CLI's hook frontend and its composition
//! speak these; the use cases that make them stay in the daemon's side.

mod answer;
mod contained;
mod recording;

pub use answer::{HookAnswer, Offered};
pub use contained::{attribute, contained_reply, element, escaped, HookMessage, REPLY_NOTE};
pub use recording::{NotRecorded, Recording, Unrecorded};
