//! What the person's door asks of the daemon for the sessions of the new core: a one-off request opens a session that has no worker.

use std::path::PathBuf;

use futures::future::BoxFuture;
use futures::stream::BoxStream;

use crate::person::{
    DaemonStopped, Entry, EntryDetail, EntryDone, PersonFailure, Refusal, Reply, Transcript,
};
use crate::CallId;

/// A one-off request, as the command line gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenSession {
    pub role: String,
    pub directory: PathBuf,
    pub text: String,
    pub degraded: bool,
}

/// The session that was opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionOpened {
    pub session: String,
    pub run: String,
    /// The record of the run's door (the key and the daemon's address are in it, for its owner alone).
    pub record: PathBuf,
    pub notes: Vec<String>,
}

/// Why no session was opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionRefusal {
    /// The role is not one the library has: `roles` are the ones it has.
    NoSuchRole { role: String, roles: Vec<String> },
    /// The start was refused by what judged it; the code says why.
    Refused { code: String, detail: String },
    /// The daemon cannot answer now: the client repeats the call under the same id.
    Unavailable { why: String },
}

/// The row of a session in the list, as the projection has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRow {
    pub session: String,
    pub run: String,
    pub state: String,
    pub why: String,
    pub detail: String,
    pub advice: String,
}

impl SessionRow {
    /// Nothing changes in the row of a session that has ended or whose start was refused.
    pub fn is_final(&self) -> bool {
        self.state == "ended" || self.state == "refused"
    }
}

/// The daemon's side of the sessions' door.
pub trait SessionKeeper: Send + Sync {
    fn open_session(
        &self,
        call: CallId,
        asked: OpenSession,
    ) -> BoxFuture<'_, Result<SessionOpened, SessionRefusal>>;

    /// The row of `session`, once there is one and each time it changes, up to its last: from the projection, with no poll. A list that
    /// cannot be read ends the rows with an error that says why, never in silence as if the session were over.
    fn follow(&self, session: String) -> BoxStream<'static, Result<SessionRow, String>>;

    /// The entries of the inbox that come from the runs of the new core, oldest first; with `ended` also those that have ended. Each of
    /// them is an ask of a run: a permission. Until the old core goes, the person's door reads this list after the old one's.
    fn list_inbox(&self, _ended: bool) -> BoxFuture<'_, Reply<Vec<Entry>>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    /// One entry of that list, by its name; refused as `NoSuchEntry` when this list has none of that name.
    fn show_entry(&self, name: String) -> BoxFuture<'_, Reply<EntryDetail>> {
        Box::pin(async move { Err(PersonFailure::Refused(Refusal::NoSuchEntry { entry: name })) })
    }

    /// The person's answer to the ask of an entry, as the fact RecordAskAnswered to its run, under the client's call; refused as
    /// `NoSuchEntry` when this list has none of that name. A runner that cannot be reached is told, and nothing is kept.
    fn answer_entry(
        &self,
        _call: CallId,
        name: String,
        _answer: String,
    ) -> BoxFuture<'_, Reply<EntryDone>> {
        Box::pin(async move { Err(PersonFailure::Refused(Refusal::NoSuchEntry { entry: name })) })
    }

    /// What `daemon stop` asks of the runs of the new core: how many run, and with `with_agents` each of them is ended through its session
    /// (StopSession) and counted when it has. Until the old core goes, the person's door adds this to the old core's count.
    fn stop_all(&self, _call: CallId, _with_agents: bool) -> BoxFuture<'_, Reply<DaemonStopped>> {
        Box::pin(async {
            Ok(DaemonStopped {
                ended: 0,
                running: 0,
            })
        })
    }

    /// What was said in a session of the new core, by the name of the session or of its run, as `worker transcript show` shows it;
    /// refused as `NoSuchWorker` when it has none of that name. Until the old core goes, the person's door asks it after the old one.
    fn transcript(&self, name: String) -> BoxFuture<'_, Reply<Transcript>> {
        Box::pin(async move {
            Err(PersonFailure::Refused(Refusal::NoSuchWorker {
                worker: name,
            }))
        })
    }
}
