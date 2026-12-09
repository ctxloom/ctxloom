//! The terminal wake's API side (owner ruling 2026-11-18): `WatchSession`,
//! which a primary terminal session's ctxloom MCP server holds open for its
//! own session, and what `GetSession` says of the wake. The checks are
//! `GetSession`'s: the daemon open, the name a session's, a session the
//! warm index holds (the bearer is the edge's).

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use daemon_board::Boards;
use daemon_proto::v1;
use pending_messages::PendingMessages;
use run_ports::Edge;
use sessions::{SessionName, SessionState};

use crate::server::{invalid, Api};
use daemon_api_contract::{ApiError, ApiRefusal};

/// Why a watch asked of a daemon still starting up is refused.
pub(crate) const WATCH_BEFORE_START_UP: &str =
    "the daemon is starting up: its start-up closes the watches the store holds, so a watch is opened after it";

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
    /// Records the watch closed when the tail is dropped.
    _open: Option<Box<dyn std::any::Any + Send + Sync>>,
}

impl SessionTail {
    /// A tail of a session nothing is pending for and no wake is outstanding
    /// on, over empty projections, with `keepalive`: the signal it yields is
    /// the empty one, again each keepalive. What an edge's own test serves.
    pub fn idle(keepalive: Duration) -> SessionTail {
        SessionTail {
            pending: PendingMessages::default(),
            board: Boards::default(),
            session: String::new(),
            keepalive,
            last: None,
            _open: None,
        }
    }

    /// How long an unchanged signal waits before it is sent again, so a
    /// watcher whose client is gone is noticed when the edge cannot send.
    pub fn keepalive(&self) -> Duration {
        self.keepalive
    }

    /// The session's signal as the projections stand now, read on the
    /// blocking pool: it takes the read
    /// models' locks, and a lock waited on from the task that awaits a watch
    /// parks an async worker.
    pub async fn current(&self) -> v1::SessionSignal {
        let (pending, board, session) = (
            self.pending.clone(),
            self.board.clone(),
            self.session.clone(),
        );
        match held_projection::blocking_side::spawn_blocking(move || {
            signal_now(&pending, &board, &session)
        })
        .await
        {
            Ok(signal) => signal,
            Err(joined) => match joined.try_into_panic() {
                Ok(panic) => std::panic::resume_unwind(panic),
                // The runtime is shutting down: this task is dropped with it.
                Err(_) => std::future::pending().await,
            },
        }
    }

    /// The next signal: the first at once, then the next that differs from
    /// the last, awaited on the positions of the projections it reads (a
    /// position is read before the signal, so a change in between is not
    /// lost). Never ends: the edge drops the tail when its client goes.
    pub async fn next_change(&mut self) -> v1::SessionSignal {
        loop {
            let (pending_at, board_at) = (self.pending.position(), self.board.position());
            let signal = self.current().await;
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

/// `session`'s signal as the projections stand now.
fn signal_now(pending: &PendingMessages, board: &Boards, session: &str) -> v1::SessionSignal {
    let pending = released(pending, board, session);
    daemon_application::signal_of(&pending, board.board().session(session))
}

/// The messages pending for `session` that no hold keeps back
/// (`session_policies::unheld`), read one projection's lock at a time: the
/// notices its children's reports wait on off the board, then what is owed
/// and which of those notices its stream holds out of the pending messages,
/// then the board again for the hold.
pub(crate) fn released(
    pending: &PendingMessages,
    board: &Boards,
    session: &str,
) -> Vec<pending_messages::PendingMessage> {
    let awaited = session_policies::awaited_notices(&board.board(), session);
    let (owed, told) = {
        let held = pending.pending();
        let told: std::collections::BTreeSet<String> = awaited
            .into_iter()
            .filter(|key| held.has_sent(session, key))
            .collect();
        (held.pending(session), told)
    };
    session_policies::unheld(&board.board(), session, &owed, &told)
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

/// A watch recorded open, recorded closed when dropped: the stream of the
/// watcher's `WatchSession` ended, whoever ended it.
struct Recorded<E: Edge + 'static> {
    edge: Arc<E>,
    holders: crate::Holders,
    session: String,
    watcher: String,
}

impl<E: Edge + 'static> Drop for Recorded<E> {
    fn drop(&mut self) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let edge = Arc::clone(&self.edge);
        let Ok(book) = sessions::watch_closed_book(&self.session, &self.watcher, "dropped") else {
            return;
        };
        // Registered before it is spawned, and let go after the write's edge:
        // the daemon's exit waits for it, so the store closes with it done.
        let held = self.holders.hold();
        runtime.spawn(async move {
            let _ = edge.handle(book).await;
            drop(edge);
            drop(held);
        });
    }
}

impl<E: Edge + 'static> Api<E> {
    /// The API, its `WatchSession` paced by `watches` (the daemon's loop
    /// publishes at the same keepalive).
    pub fn watching(self, watches: Arc<daemon_application::WatchPace>) -> Api<E> {
        Api {
            watches: Some(watches),
            ..self
        }
    }

    /// `WatchSession`: the session `request` names, watched from now; the
    /// watch is recorded open on the session, and closed when the stream is
    /// dropped.
    pub async fn watch_session(
        &self,
        request: v1::WatchSessionRequest,
    ) -> Result<SessionTail, ApiError> {
        let watches = self.watches.as_ref().ok_or_else(|| ApiError::Failed {
            detail: "this daemon watches no session".to_string(),
        })?;
        // Its start-up closes every watch the board holds, this daemon's own
        // included, so a watch recorded before it is done reads closed while
        // its stream stays open; the caller opens it again.
        if self.parts.hosting.phase() == v1::daemon::Phase::Starting {
            return Err(ApiError::Failed {
                detail: WATCH_BEFORE_START_UP.to_string(),
            });
        }
        let name = SessionName::parse(&request.name)
            .map_err(|rejection| invalid(&request.name, &rejection))?;
        let session = name.uid();
        if self.parts.index.index().find_by_id(&session).is_none() {
            return Err(ApiError::from(ApiRefusal::of(&v1::SessionNotFound {
                name: request.name.clone(),
            })));
        }
        let watcher = format!("mcp:{}", uuid::Uuid::now_v7());
        self.parts
            .edge
            .handle(
                sessions::watch_opened_book(&session, &watcher)
                    .map_err(ApiError::stream_id_invalid)?,
            )
            .await
            .map_err(|failure| ApiError::Failed {
                detail: format!("the watch was not recorded: {failure:?}"),
            })?;
        let recorded = Recorded {
            edge: Arc::clone(&self.parts.edge),
            holders: self.holders.clone(),
            session: session.clone(),
            watcher,
        };
        Ok(SessionTail {
            pending: self.parts.pending.clone(),
            board: self.parts.board.clone(),
            keepalive: watches.keepalive(),
            last: None,
            _open: Some(Box::new(recorded)),
            session,
        })
    }
}

#[cfg(test)]
#[path = "watch.test.rs"]
mod tests;
