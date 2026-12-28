//! What the daemon reads from its events: the worker list, the transcript and the inbox. Each is a projector with a table of its
//! own (nobody reads another's), every row with the sequence of its event, so that an event told again changes nothing; and the
//! questions that read them, which answer in the port's own types.
//!
//! A projection may be behind: a command that changes something and then shows it waits for the projector by name
//! (`handle_sync`), which is [`WORKER_LIST`], [`TRANSCRIPT`] and [`INBOX`].

angzarr_embedded::include_generated!();

pub mod default_inbox;
pub mod default_transcript;
pub mod default_worker_list;
mod query;
mod table;

pub use query::{
    ended_after, entries, list, mark_entry, messages_of, row_named, runs_of, turn_has_ended,
    turns_of, Ended, EntryRow, ListRow, MarkAt, Marks, RunRow,
};
pub use table::{create, entry_name};

/// The names of the three projectors, which a command waits for.
pub const WORKER_LIST: &str = "projector-worker-list";
pub const TRANSCRIPT: &str = "projector-transcript";
pub const INBOX: &str = "projector-inbox";
