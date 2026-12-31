//! What the person's service of the daemon answers with: the port the daemon fills and `door-grpc` serves. The types
//! are the port's own, in the domain's words; the wire's are in `door-proto`.
//!
//! Every call that changes something is given the client's [`CallId`]: a call repeated under one changes nothing twice,
//! and that is the keeper's to hold. A refusal is a typed [`Refusal`], never a sentence; the client words it.

use std::path::PathBuf;
use std::time::Duration;

use futures::future::BoxFuture;

use crate::door::DoorError;
use crate::ids::{CallId, WorkerName};
use worker_rules::{At, MessageId, Way};

/// Why a call of the person's did not go through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PersonFailure {
    /// The keeper answered, and the answer is no.
    Refused(Refusal),
    /// The keeper could not answer now: the client repeats the call under the same id.
    Unavailable(DoorError),
    /// This daemon does not do what was asked yet: a placeholder keeper says so, and the client does not repeat the call.
    NotBuilt(DoorError),
}

impl From<Refusal> for PersonFailure {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<DoorError> for PersonFailure {
    fn from(error: DoorError) -> Self {
        Self::Unavailable(error)
    }
}

/// What a keeper answers.
pub type Reply<T> = Result<T, PersonFailure>;

/// What a refusal's `problem` begins with when a hook that can forbid something, which the role's program cannot carry, refuses the
/// start: the daemon tells a worker that goes on from a start that is refused for another reason by it.
pub const GUARD_LOST: &str = "guard-not-carried";

impl Refusal {
    /// Whether a lost guard is why this refusal was made.
    pub fn is_guard_lost(&self) -> bool {
        matches!(self, Refusal::RoleInvalid { problem, .. } if problem.starts_with(GUARD_LOST))
    }
}

/// A refusal: the reason and the names that a sentence of it needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    NoSuchWorker {
        worker: String,
    },
    /// `roles` are the roles there are.
    NoSuchRole {
        role: String,
        roles: Vec<String>,
    },
    NoContainer {
        role: String,
    },
    PromptsOff {
        role: String,
    },
    NoSuchEntry {
        entry: String,
    },
    EntryEnded {
        entry: String,
        since: At,
        /// How it ended, in a word: answered, declined, closed, resent or dismissed.
        how: String,
    },
    /// The answer is no option of this ask; `options` are the ones that are.
    NotAnOption {
        entry: String,
        options: Vec<String>,
    },
    /// `kinds` are the kinds that the command fits.
    WrongKind {
        entry: String,
        kinds: Vec<EntryKind>,
    },
    /// What is wrong in a role's file: the file, the key, what it may be, and the stable code of the problem.
    RoleInvalid {
        role: String,
        file: String,
        key: String,
        allowed: Vec<String>,
        problem: String,
    },
    /// The role's permission mode is one that this host does not support yet.
    ModeNotSupported {
        role: String,
        mode: String,
    },
    /// What is wrong in the settings file: the file, the key, what it may be, and the stable code of the problem.
    ConfigInvalid {
        file: String,
        key: String,
        allowed: Vec<String>,
        problem: String,
    },
}

/// What a retitle came to, as the worker decided it: the title was set by hand, or the model is asked for a new one, or neither (a title
/// that said nothing, or a conversation with no first message to make a title from).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retitled {
    pub set: bool,
    pub asked: bool,
}

/// A file of a library as it is seen: its path below the library's folder and the id of its content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryFile {
    pub path: String,
    pub id: String,
}

/// A file that a change touched: its id before and after; empty is none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryChange {
    pub file: String,
    pub before: String,
    pub after: String,
}

/// What looking at a library found: the files that somebody else changed since it was last seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LibraryObserved {
    pub found: u32,
}

/// What telling a change came to: false when it was told before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LibraryChangeRecorded {
    pub recorded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnMessage {
    pub id: MessageId,
    /// `None`: the person.
    pub from: Option<WorkerName>,
    pub way: Way,
    pub text: String,
    pub again: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnHow {
    Answered,
    Failed,
    Cut,
    Limit,
}

/// What the daemon has of a worker's turns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Transcript {
    pub turns: Vec<Turn>,
    /// The worker's running agent keeps its record in an older form than this daemon reads without changing it, and the daemon does not
    /// open it while the agent lives: the newest turns of that run are told by its runner later.
    pub behind: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    pub messages: Vec<TurnMessage>,
    pub text: String,
    pub how: TurnHow,
    /// The worker's copy of the turn lacks what came after the cut.
    pub cut: bool,
}

// --- watching ---------------------------------------------------------------------------------------------------------------

/// What a watcher has been shown, which it keeps and tells again with each call: so that a repeated call repeats nothing and a daemon
/// that was away and is back, asked with the same cursor, leaves nothing out. Whole turns up to `after` (the sequence of the last
/// finished turn shown) and, of the turn `turn` of `run`, `offset` bytes of its text as pieces.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WatchCursor {
    /// False for the first call: the watcher begins at the start of the turn that runs, and the answer says where that is.
    pub begun: bool,
    pub after: i64,
    pub run: String,
    pub turn: u32,
    pub offset: u64,
    /// A fingerprint of the bytes of that turn that were shown, so that the rest of a turn whose text was let go is made up only from the
    /// same words.
    pub check: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchItem {
    /// What the agent wrote in the turn that runs, in order.
    Piece(String),
    /// A turn has ended. `text` is the turn's whole answer, which the watcher shows only when `shown` is false: it was not shown as pieces.
    Turn {
        how: TurnHow,
        text: String,
        shown: bool,
    },
    /// A part of the turn that ended could not be made up from what the daemon holds or the run's record: it was left out here, and the
    /// transcript has it.
    Left,
    /// The worker is closed: nothing more comes.
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watched {
    pub items: Vec<WatchItem>,
    pub cursor: WatchCursor,
}

// --- the inbox ------------------------------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    Permission,
    Question,
    Request,
    Agreement,
    MayBeLost,
    GivenUp,
    Notice,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub kind: EntryKind,
    pub from: WorkerName,
    pub until: Option<At>,
    pub what: String,
    /// How it ended, when it has.
    pub how: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryDetail {
    pub entry: Entry,
    /// All of it, uncut.
    pub detail: String,
    /// The options that answer it, in the program's words.
    pub options: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryDone {
    pub name: String,
    /// Recorded, and the runner could not be reached: it is passed on when it can.
    pub waits: bool,
    /// The run declined the ask meanwhile.
    pub late: bool,
}

// --- the daemon ---------------------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DaemonStopped {
    /// Agents ended by this call.
    pub ended: u32,
    /// Agents that run still.
    pub running: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SettingValue {
    Time(Duration),
    Flag(bool),
    /// Names, such as the folders that hold build output.
    List(Vec<String>),
    /// A size in bytes.
    Bytes(u64),
    /// A name, such as the model that makes titles; empty means none.
    Text(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    pub name: String,
    pub value: SettingValue,
    /// The file it was read from; `None`: ctxloom's own choice.
    pub file: Option<PathBuf>,
}

/// The daemon's side of the person's commands, which `door-grpc` serves. In the daemon's real shape the answers come from
/// the worker list's tables and the worker's commands; a test passes a scripted one.
///
/// Each call that changes something is given the client's [`CallId`], and a call repeated under one changes nothing twice.
pub trait PersonKeeper: Send + Sync {
    /// Sets the title of the present conversation by hand (it stays until the next clear); an empty `title` asks the model for a new one.
    fn retitle_worker(
        &self,
        _call: CallId,
        _worker: WorkerName,
        _title: String,
    ) -> BoxFuture<'_, Reply<Retitled>> {
        Box::pin(async {
            Err(PersonFailure::NotBuilt(DoorError::new(
                "this daemon does not retitle",
            )))
        })
    }
    /// The library as it is now: what differs from what the record holds is recorded as somebody else's change.
    fn observe_library(
        &self,
        _call: CallId,
        _library: String,
        _files: Vec<LibraryFile>,
    ) -> BoxFuture<'_, Reply<LibraryObserved>> {
        Box::pin(async {
            Err(PersonFailure::NotBuilt(DoorError::new(
                "this daemon does not record the library's changes",
            )))
        })
    }
    /// What a command did to the files of a library, told once under `change`.
    fn record_library_change(
        &self,
        _call: CallId,
        _library: String,
        _change: String,
        _files: Vec<LibraryChange>,
    ) -> BoxFuture<'_, Reply<LibraryChangeRecorded>> {
        Box::pin(async {
            Err(PersonFailure::NotBuilt(DoorError::new(
                "this daemon does not record the library's changes",
            )))
        })
    }
    fn transcript(&self, worker: WorkerName) -> BoxFuture<'_, Reply<Transcript>>;
    /// What came after `cursor`, waiting until there is something: the pieces of the turn that runs and the turns that ended. The answer
    /// holds the cursor that goes with the next call.
    fn watch(&self, _worker: WorkerName, _cursor: WatchCursor) -> BoxFuture<'_, Reply<Watched>> {
        Box::pin(async {
            Err(PersonFailure::NotBuilt(DoorError::new(
                "this daemon does not serve a watch",
            )))
        })
    }
    /// What is open, oldest first; with `ended` also what has ended, each with how.
    fn list_inbox(&self, ended: bool) -> BoxFuture<'_, Reply<Vec<Entry>>>;
    fn show_entry(&self, name: String) -> BoxFuture<'_, Reply<EntryDetail>>;
    fn answer_entry(
        &self,
        call: CallId,
        name: String,
        answer: String,
    ) -> BoxFuture<'_, Reply<EntryDone>>;
    fn resend_entry(&self, call: CallId, name: String) -> BoxFuture<'_, Reply<EntryDone>>;
    fn dismiss_entry(&self, call: CallId, name: String) -> BoxFuture<'_, Reply<EntryDone>>;
    /// Ends the agents if `with_agents`, and says how many run still. The process ends by the supervisor's stop.
    fn stop_daemon(&self, call: CallId, with_agents: bool) -> BoxFuture<'_, Reply<DaemonStopped>>;
    /// The settings in force, each with where it comes from. The daemon reads the files, not the command.
    fn settings(&self) -> BoxFuture<'_, Reply<Vec<Setting>>>;
}
