//! The terminal wake's API side (owner ruling 2026-11-18): `WatchSession`,
//! which a primary terminal session's ctxloom MCP server holds open for its
//! own session, and what `GetSession` says of the wake. The checks are
//! `GetSession`'s: the daemon open, the name a session's, a session the
//! warm index holds (the bearer is the edge's).

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use daemon_application::OpenWatch;
use daemon_board::Boards;
use daemon_proto::v1;
use pending_messages::PendingMessages;
use run_ports::Edge;
use sessions::{SessionName, SessionState};

use crate::server::{invalid, Api};
use daemon_api_contract::{ApiError, ApiRefusal};

/// A watched session's signals, as `WatchSession` streams them: the one it
/// opened with, then each change, awaited as a future (the API's edge drives
/// it on a task, so a watch parks no thread). Its session is watched until
/// it is dropped.
pub struct SessionTail {
    pending: PendingMessages,
    board: Boards,
    session: String,
    keepalive: Duration,
    /// The signal last yielded, none before the first.
    last: Option<v1::SessionSignal>,
    _open: OpenWatch,
}

impl SessionTail {
    /// A tail of a session nothing is pending for and no wake is outstanding
    /// on, over empty projections, with `keepalive`: the signal it yields is
    /// the empty one, again each keepalive. What an edge's own test serves.
    pub fn idle(keepalive: Duration) -> SessionTail {
        let watches = daemon_application::SessionWatches::new(keepalive);
        SessionTail {
            pending: PendingMessages::default(),
            board: Boards::default(),
            session: String::new(),
            keepalive,
            last: None,
            _open: watches.open(""),
        }
    }

    /// How long an unchanged signal waits before it is sent again, so a
    /// watcher whose client is gone is noticed when the edge cannot send.
    pub fn keepalive(&self) -> Duration {
        self.keepalive
    }

    /// The session's signal as the projections stand now.
    pub fn current(&self) -> v1::SessionSignal {
        let pending = self.pending.pending().pending(&self.session);
        let signal =
            daemon_application::signal_of(&pending, self.board.board().session(&self.session));
        signal
    }

    /// The next signal: the first at once, then the next that differs from
    /// the last, awaited on the positions of the projections it reads (a
    /// position is read before the signal, so a change in between is not
    /// lost). Never ends: the edge drops the tail when its client goes.
    pub async fn next_change(&mut self) -> v1::SessionSignal {
        loop {
            let (pending_at, board_at) = (self.pending.position(), self.board.position());
            let signal = self.current();
            if self.last.as_ref() != Some(&signal) {
                self.last = Some(signal.clone());
                return signal;
            }
            let mut pending = std::pin::pin!(self.pending.changed(pending_at));
            let mut board = std::pin::pin!(self.board.changed(board_at));
            std::future::poll_fn(|cx| {
                let pending = pending.as_mut().poll(cx).is_ready();
                let board = board.as_mut().poll(cx).is_ready();
                match pending || board {
                    true => std::task::Poll::Ready(()),
                    false => std::task::Poll::Pending,
                }
            })
            .await;
        }
    }
}

/// What `session show` says of a session's wake: `outstanding`, `not
/// answered`, or nothing.
pub(crate) fn wake_of(state: Option<&SessionState>) -> &'static str {
    match state {
        Some(state) if !state.wake_outstanding.is_empty() => "outstanding",
        Some(state) if !state.wake_unanswered.is_empty() => "not answered",
        _ => "",
    }
}

impl<E: Edge> Api<E> {
    /// The API, its `WatchSession` watching through `watches` (shared with
    /// the daemon's loop, which publishes).
    pub fn watching(self, watches: Arc<daemon_application::SessionWatches>) -> Api<E> {
        Api {
            watches: Some(watches),
            ..self
        }
    }

    /// Whether `session`'s (its stable id) ctxloom MCP server watches it.
    pub(crate) fn wakeable(&self, session: &str) -> bool {
        self.watches
            .as_ref()
            .is_some_and(|watches| watches.is_watched(session))
    }

    /// `WatchSession`: the session `request` names, watched from now.
    pub async fn watch_session(
        &self,
        request: v1::WatchSessionRequest,
    ) -> Result<SessionTail, ApiError> {
        let watches = self.watches.as_ref().ok_or_else(|| ApiError::Failed {
            detail: "this daemon watches no session".to_string(),
        })?;
        let name = SessionName::parse(&request.name)
            .map_err(|rejection| invalid(&request.name, &rejection))?;
        let session = name.uid();
        if self.parts.index.index().find_by_id(&session).is_none() {
            return Err(ApiError::from(ApiRefusal::of(&v1::SessionNotFound {
                name: request.name.clone(),
            })));
        }
        Ok(SessionTail {
            pending: self.parts.pending.clone(),
            board: self.parts.board.clone(),
            keepalive: watches.keepalive(),
            last: None,
            _open: watches.open(&session),
            session,
        })
    }
}

#[cfg(test)]
#[path = "watch.test.rs"]
mod tests;
