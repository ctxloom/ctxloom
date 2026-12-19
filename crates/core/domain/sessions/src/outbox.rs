//! The outbox signal on the session: what its client-side hold of facts is
//! doing, as the one fact a flusher sends (`RecordOutboxMoved`, before it
//! delivers a held batch and after it settled) and the [`OutboxState`] it
//! folds into. It is a fact of something that already happened, so never
//! refused: recorded on a live session, nothing on a stream with none.
//!
//! "Queued" begins while no daemon is reachable, so it is no fact: it is
//! said by the client that held the record. The fold knows QUEUED only as a
//! settled flush that left records held.

use angzarr_embedded::Timestamp;

use crate::{
    live, OutboxMoved, OutboxNoticeSaid, OutboxPhase, OutboxState, RecordOutboxMoved,
    RecordOutboxNoticeSaid, SessionEvent, SessionState,
};

/// What a move's fact records: its event, on a live session. A settled
/// move's phase is the one the records still held make true: CLEAR for none,
/// else QUEUED.
pub(crate) fn moved(held: &SessionState, fact: RecordOutboxMoved) -> Option<OutboxMoved> {
    live(held).ok()?;
    Some(match fact.phase {
        OutboxPhase::Draining => OutboxMoved {
            phase: OutboxPhase::Draining,
            entries: fact.entries,
            oldest: fact.oldest,
            delivered: 0,
            duplicate: 0,
            set_aside: 0,
            last_key: String::new(),
        },
        OutboxPhase::Queued | OutboxPhase::Clear => OutboxMoved {
            phase: settled_phase(fact.entries),
            entries: fact.entries,
            oldest: fact.oldest,
            delivered: fact.delivered,
            duplicate: fact.duplicate,
            set_aside: fact.set_aside,
            last_key: fact.key,
        },
    })
}

/// The phase a settled flush leaves, by the records it left held.
fn settled_phase(remaining: u32) -> OutboxPhase {
    if remaining == 0 {
        OutboxPhase::Clear
    } else {
        OutboxPhase::Queued
    }
}

/// The external id of the fact that the clear flushed under `flushed_key` was
/// said to `session`'s agent: `outbox-said:<session>:<flushed key>`.
pub fn outbox_said_key(session: &str, flushed_key: &str) -> String {
    format!("outbox-said:{session}:{flushed_key}")
}

/// What a notice-said fact records: its event, on a live session.
pub(crate) fn notice_said(
    held: &SessionState,
    fact: RecordOutboxNoticeSaid,
) -> Option<OutboxNoticeSaid> {
    live(held).ok()?;
    Some(OutboxNoticeSaid {
        flushed_key: fact.flushed_key,
    })
}

/// Fold an outbox event into `state`, recorded at `recorded_at`. A drain
/// starts a new phase and keeps what the last settled flush said; a settled
/// move replaces the whole.
pub(crate) fn apply(state: &mut SessionState, event: &SessionEvent, recorded_at: Timestamp) {
    match event {
        SessionEvent::OutboxMoved(moved) if moved.phase == OutboxPhase::Draining => {
            let last = state.outbox.take();
            state.outbox = Some(OutboxState {
                phase: OutboxPhase::Draining,
                entries: moved.entries,
                oldest: moved.oldest,
                at: recorded_at,
                ..last.unwrap_or_else(|| settled(0, None, String::new(), (0, 0, 0), recorded_at))
            });
        }
        SessionEvent::OutboxMoved(moved) => {
            state.outbox = Some(settled(
                moved.entries,
                moved.oldest,
                moved.last_key.clone(),
                (moved.delivered, moved.duplicate, moved.set_aside),
                recorded_at,
            ));
        }
        // Which clear was said; an outbox no fact touched has none to say.
        SessionEvent::OutboxNoticeSaid(said) => {
            if let Some(outbox) = state.outbox.as_mut() {
                outbox.said_key.clone_from(&said.flushed_key);
            }
        }
        _ => {}
    }
}

/// The outbox as a settled flush leaves it: CLEAR when nothing remains,
/// QUEUED when records do.
fn settled(
    remaining: u32,
    oldest: Option<Timestamp>,
    flushed_key: String,
    (delivered, duplicate, set_aside): (u32, u32, u32),
    at: Timestamp,
) -> OutboxState {
    OutboxState {
        phase: settled_phase(remaining),
        entries: remaining,
        oldest,
        at,
        flushed_key,
        delivered,
        duplicate,
        set_aside,
        said_key: String::new(),
    }
}
