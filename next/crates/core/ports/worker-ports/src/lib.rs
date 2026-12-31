//! Traits and types between a worker's parts: the agent body, the run record, the door keeper, the runner lock, clock and named moments.
//!
//! Only traits and types: no clock is read, no thread started and no file touched here. The clock
//! and the moments of the tests are in the crate `worker-test-support`.

mod body;
mod conversation;
mod door;
mod ending;
mod ids;
mod lock;
mod mode;
mod model;
pub mod outside;
mod person;
mod record;
mod records;
mod session;
mod tag;
mod time;
mod worker_door;

pub use body::{
    AgentBody, HandOver, MaybeGiven, NotGiven, NotTaken, Place, Role, StartError, StartOrder,
    WorkerAt, PROTOCOL,
};
pub use conversation::{ConversationAt, Conversations, Holding, LaunchVariables, Looked};
pub use door::{AskAnswer, DoorError, DoorKeeper, KeptTree, RunDoor, Tool, ToolAnswer, WorkerInfo};
pub use ending::{CannotEnd, CannotIdentify, Ended, Ending, GONE_START};
pub use ids::{CallId, ConversationId, DoorAddress, Process, RunId, WorkerName};
pub use lock::{Held, RunnerLock, Taken};
pub use mode::{Mode, ModeReader};
pub use model::{Model, ModelFailure};
pub use person::{
    Cleared, Closed, ClosedChild, DaemonStopped, End, Entry, EntryDetail, EntryDone, EntryKind,
    LibraryChange, LibraryChangeRecorded, LibraryFile, LibraryObserved, NotRemoved, OpenWorker,
    PersonFailure, PersonKeeper, Refusal, Reply, ResumeWorker, Retitled, RunLine, SendTo, Sent,
    Setting, SettingValue, Started, State, StateKind, Stopped, TerminalOrder, Transcript, Turn,
    TurnHow, TurnMessage, WatchCursor, WatchItem, Watched, WorkerDetail, WorkerRow, GUARD_LOST,
};
pub use record::{RecordError, RunRecord, Seen, TurnEnd};
pub use records::{NoRecords, ReadFailure, Record, RunRecords, Runner};
pub use session::{OpenSession, SessionKeeper, SessionOpened, SessionRefusal, SessionRow};
pub use tag::{ids_in, message_tag};
pub use time::{Clock, Moment, Moments, NoMoments};
pub use worker_door::{
    RunPlace, RunSummary, WorkerCall, WorkerDone, WorkerFailure, WorkerKeeper, WorkerLine,
    WorkerRefusal, WorkerShown,
};
pub use worker_rules::{run_root, At, MessageId, Way};

/// This crate's en-US messages, its name first.
pub const EN_US: (&str, &str) = (
    env!("CARGO_PKG_NAME"),
    include_str!("../locales/en-US/messages.ftl"),
);

/// One value of every error, for the catalog test.
#[cfg(any(test, feature = "test-support"))]
pub fn diagnostic_samples() -> Vec<Box<dyn coded_diagnostic::Diagnostic>> {
    vec![
        Box::new(StartError::new("no such program")),
        Box::new(NotTaken::new("the agent had exited")),
        Box::new(MaybeGiven::new("the write began and then failed")),
        Box::new(RecordError::new("the store is closed")),
        Box::new(ReadFailure::new("the file is damaged")),
        Box::new(DoorError::new("the run is not recorded")),
        Box::new(Taken::ByAnother {
            worker: "brave-otter".into(),
        }),
        Box::new(Taken::Unreadable {
            worker: "brave-otter".into(),
            ext_err_txt: "permission denied".into(),
        }),
        Box::new(CannotIdentify {
            pid: 4242,
            ext_err_txt: "no such process".into(),
            gone: true,
        }),
        Box::new(CannotEnd {
            pid: 4242,
            ext_err_txt: "operation not permitted".into(),
        }),
        Box::new(ModelFailure::UsageLimit { lifts_at: None }),
        Box::new(ModelFailure::NoLogin),
        Box::new(ModelFailure::Failed {
            why: "the program timed out".into(),
        }),
    ]
}

#[cfg(test)]
#[path = "lib.test.rs"]
mod tests;
