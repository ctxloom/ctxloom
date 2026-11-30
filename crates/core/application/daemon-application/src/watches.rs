//! The sessions watched for the terminal wake (owner ruling 2026-11-18): a
//! primary terminal session's ctxloom MCP server holds a `WatchSession` of
//! its own session, and posts a wake on its engine's messaging socket when
//! a message would wake it. A watch reads the signal itself from the
//! projections it is made of ([`signal_of`]: the pending wakes and the wake
//! outstanding) and awaits their positions, so it is a task that parks no
//! thread (daemon-api's `SessionTail`). A session is watched while its
//! record holds a watch open: what `supported` offers a wake to a primary on.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use daemon_proto::v1::SessionSignal;
use pending_messages::PendingMessage;
use run_ports::Edge;
use sessions::{SessionState, Urgency};

use crate::Daemon;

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

/// How often a watch repeats an unchanged signal. Whether a session is
/// watched is the session's own record (its recorded `WatchOpened` and
/// `WatchClosed`: `sessions::wakeable`), never a count held here.
pub struct WatchPace {
    keepalive: Duration,
}

impl WatchPace {
    /// An unchanged signal sent again each `keepalive`.
    pub fn new(keepalive: Duration) -> Arc<WatchPace> {
        Arc::new(WatchPace { keepalive })
    }

    /// How often an unchanged signal is sent again.
    pub fn keepalive(&self) -> Duration {
        self.keepalive
    }
}

impl<E: Edge + 'static> Daemon<E> {
    /// The sessions a watch is recorded open of, as the board folds them
    /// (stable ids).
    pub(crate) fn wakeable(&self) -> BTreeSet<String> {
        self.board
            .projector()
            .board()
            .sessions()
            .filter(|(_, state)| sessions::wakeable(state))
            .map(|(id, _)| id.to_string())
            .collect()
    }

    /// Close each watch the board holds open: a watch is an open stream of
    /// the daemon that served it, and this daemon holds `daemon.lock`, so no
    /// earlier daemon's stream is open (`daemon-start`). Whether it closed
    /// any.
    pub(crate) async fn close_stale_watches(&mut self) -> bool {
        let stale: Vec<(String, String)> = self
            .board
            .projector()
            .board()
            .sessions()
            .flat_map(|(id, state)| {
                state
                    .watchers
                    .iter()
                    .map(|watcher| (id.to_string(), watcher.clone()))
                    .collect::<Vec<_>>()
            })
            .collect();
        for (session, watcher) in &stale {
            let book = sessions::watch_closed_book(session, watcher, "daemon-start");
            if let Err(error) = self.edge.handle(book).await {
                (self.say)(&format!("{session}: a stale watch not closed: {error:?}"));
            }
        }
        !stale.is_empty()
    }
}

#[cfg(test)]
#[path = "watches.test.rs"]
mod tests;
