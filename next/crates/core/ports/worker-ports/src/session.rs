//! What the person's door asks of the daemon for the sessions of the new core: a one-off request opens a session that has no worker.

use std::path::PathBuf;

use futures::future::BoxFuture;
use futures::stream::BoxStream;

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

    /// The row of `session`, once there is one and each time it changes, up to its last: from the projection, with no poll.
    fn follow(&self, session: String) -> BoxStream<'static, SessionRow>;
}
