//! The sessions watched for the terminal wake (owner ruling 2026-11-18): a
//! primary terminal session's ctxloom MCP server holds a `WatchSession` of
//! its own session, and posts a wake on its engine's messaging socket when
//! a message would wake it. A watch reads the signal itself from the
//! projections it is made of ([`signal_of`]: the pending wakes and the wake
//! outstanding) and awaits their positions, so it is a task that parks no
//! thread (daemon-api's `SessionTail`); this registry only counts the open
//! watches. A session is watched while a watch of it is open: what
//! `supported` offers a wake to a primary on.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use daemon_proto::v1::SessionSignal;
use pending_messages::PendingMessage;
use sessions::{SessionState, Urgency};

/// How often an unchanged signal is sent again.
pub const KEEPALIVE: Duration = Duration::from_secs(5);

/// The signal of a session with `pending` messages, as its `state` stands:
/// the ids of its pending wakes, in the order sent, and its outstanding
/// wake.
pub fn signal_of(pending: &[PendingMessage], state: Option<&SessionState>) -> SessionSignal {
    SessionSignal {
        wakes: pending
            .iter()
            .filter(|message| message.urgency == Urgency::Wake)
            .map(|message| message.message_id.clone())
            .collect(),
        outstanding_wake: state
            .map(|state| state.wake_outstanding.clone())
            .unwrap_or_default(),
    }
}

/// How many watches of each session are open.
#[derive(Default)]
struct Table {
    open: BTreeMap<String, usize>,
}

/// The watched sessions, shared by the daemon's loop (which asks which
/// are watched) and its API (whose `WatchSession` opens a watch). The count
/// is in memory until the watch's opening and closing are recorded facts.
pub struct SessionWatches {
    table: Mutex<Table>,
    keepalive: Duration,
}

impl SessionWatches {
    /// No session watched; an unchanged signal sent again each `keepalive`.
    pub fn new(keepalive: Duration) -> Arc<SessionWatches> {
        Arc::new(SessionWatches {
            table: Mutex::new(Table::default()),
            keepalive,
        })
    }

    fn table(&self) -> MutexGuard<'_, Table> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How often an unchanged signal is sent again.
    pub fn keepalive(&self) -> Duration {
        self.keepalive
    }

    /// A watch of `session` (its stable id) is open until the guard drops.
    pub fn open(self: &Arc<Self>, session: &str) -> OpenWatch {
        *self.table().open.entry(session.to_string()).or_default() += 1;
        OpenWatch {
            watches: Arc::clone(self),
            session: session.to_string(),
        }
    }

    /// Whether a watch of `session` is open.
    pub fn is_watched(&self, session: &str) -> bool {
        self.table().open.contains_key(session)
    }

    /// Every session a watch is open of.
    pub fn watched(&self) -> BTreeSet<String> {
        self.table().open.keys().cloned().collect()
    }
}

/// One open watch of a session: closed when dropped.
pub struct OpenWatch {
    watches: Arc<SessionWatches>,
    session: String,
}

impl Drop for OpenWatch {
    fn drop(&mut self) {
        let mut table = self.watches.table();
        let Some(count) = table.open.get_mut(&self.session) else {
            return;
        };
        *count = count.saturating_sub(1);
        if *count == 0 {
            table.open.remove(&self.session);
        }
    }
}

#[cfg(test)]
#[path = "watches.test.rs"]
mod tests;
