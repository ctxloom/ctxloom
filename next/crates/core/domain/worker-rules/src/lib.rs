//! Pure rules of a worker: the queue of waiting messages, what a cut turn leaves unanswered, growing waits, give-up; no I/O, no clock.
//!
//! Every decision here is a function of what it is given, so the aggregates of the
//! next step call it from their `apply_*` and their handlers, and a test calls it
//! with a table. Nothing reads the time: a moment comes in as an argument.

mod at;
mod follow;
mod ids;
mod mailbox;
mod patience;
mod title;
mod way;
mod wire;

pub use at::At;
pub use follow::{follows, wakes_stopped, Cut, Follow, Sender, WorkerKind};
pub use ids::{
    call_command, check_name, program_id, run_id, run_number, run_root, run_worker, session_of,
    session_root, worker_root, BadName,
};
pub use mailbox::{Accepted, Mailbox, Offer, Turn};
pub use patience::{Next, Patience};
pub use title::{made_of as title_made_of, request as title_request, TITLE_LIMIT};
pub use way::{lowered, MessageId, Way};

/// The most that one message may hold, in bytes: it must fit into what the agent can hold in its conversation. How many messages wait
/// for a worker has no limit.
pub const MESSAGE_LIMIT: usize = 512 * 1024;
