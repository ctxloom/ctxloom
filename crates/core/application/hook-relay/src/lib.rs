//! The hook relay's vocabulary (client boundary, owner ruling 2026-12-03): what
//! `hook <engine> execute` answers its engine ([`HookAnswer`], [`Offered`]),
//! what the recording of the hook's observations did not record
//! ([`Recording`], [`Unrecorded`], [`NotRecorded`]), and the holds a daemon has
//! not taken ([`undelivered`]). The CLI's hook frontend and its composition
//! speak these; the use cases that make them stay in the daemon's side.

mod answer;
mod recording;
mod undelivered;

pub use answer::{HookAnswer, Offered};
pub use recording::{NotRecorded, Recording, Unrecorded};
pub use undelivered::{undelivered, Undelivered};
