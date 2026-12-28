//! What the daemon reads from its events: the seat list, the transcript and the inbox. Each is a projector with a table of its
//! own (nobody reads another's), every row with the sequence of its event, so that an event told again changes nothing; and the
//! questions that read them, which answer in the port's own types.
//!
//! A projection may be behind: a command that changes something and then shows it waits for the projector by name
//! (`handle_sync`), which is [`SEAT_LIST`], [`TRANSCRIPT`] and [`INBOX`].

pub mod wire {
    include!(concat!(env!("OUT_DIR"), "/ctxloom.next.seatlist.v1.rs"));
}
pub mod domain {
    include!(concat!(
        env!("OUT_DIR"),
        "/ctxloom.next.seatlist.v1.domain.rs"
    ));
}
#[allow(
    clippy::too_many_lines,
    reason = "the generated adapters of three projectors that follow a score of events"
)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/angzarr-adapters.rs"));
}
pub use generated::adapters;
include!(concat!(env!("OUT_DIR"), "/angzarr-register.rs"));

pub mod default_inbox;
pub mod default_seat_list;
pub mod default_transcript;
mod query;
mod table;

pub use query::{
    ended_after, entries, list, mark_entry, messages_of, row_named, runs_of, turn_has_ended,
    turns_of, Ended, EntryRow, ListRow, MarkAt, Marks, RunRow,
};
pub use table::{create, entry_name};

/// The names of the three projectors, which a command waits for.
pub const SEAT_LIST: &str = "projector-seat-list";
pub const TRANSCRIPT: &str = "projector-transcript";
pub const INBOX: &str = "projector-inbox";
