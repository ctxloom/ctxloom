//! The outbox signal on the session: what its client-side hold of facts is
//! doing, as the two facts a flusher sends (`RecordOutboxDraining` before it
//! delivers a held batch, `RecordOutboxFlushed` after it settled) and the
//! [`OutboxState`] they fold into. Both are facts of something that already
//! happened, so never refused: recorded on a live session, nothing on a
//! stream with none.
//!
//! "Queued" begins while no daemon is reachable, so it is no fact: it is
//! said by the client that held the record. The fold knows QUEUED only as a
//! settled flush that left records held.

use angzarr_embedded::Timestamp;

use crate::{
    live, OutboxDraining, OutboxFlushed, OutboxNoticeSaid, OutboxPhase, OutboxState,
    RecordOutboxDraining, RecordOutboxFlushed, RecordOutboxNoticeSaid, SessionEvent, SessionState,
};

/// What a drain's fact records: its event, on a live session.
pub(crate) fn draining(held: &SessionState, fact: RecordOutboxDraining) -> Option<OutboxDraining> {
    live(held).ok()?;
    Some(OutboxDraining {
        entries: fact.entries,
        oldest: fact.oldest,
    })
}

/// What a flush's fact records: its event, on a live session.
pub(crate) fn flushed(held: &SessionState, fact: RecordOutboxFlushed) -> Option<OutboxFlushed> {
    live(held).ok()?;
    Some(OutboxFlushed {
        delivered: fact.delivered,
        duplicate: fact.duplicate,
        set_aside: fact.set_aside,
        remaining: fact.remaining,
        oldest_remaining: fact.oldest_remaining,
        last_key: fact.last_key,
    })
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
/// starts a new phase and keeps what the last settled flush said; a flush
/// replaces the whole.
pub(crate) fn apply(state: &mut SessionState, event: &SessionEvent, recorded_at: Timestamp) {
    match event {
        SessionEvent::OutboxDraining(draining) => {
            let last = state.outbox.take();
            state.outbox = Some(OutboxState {
                phase: OutboxPhase::Draining,
                entries: draining.entries,
                oldest: draining.oldest,
                at: recorded_at,
                ..last.unwrap_or_else(|| settled(0, None, String::new(), (0, 0, 0), recorded_at))
            });
        }
        SessionEvent::OutboxFlushed(flushed) => {
            state.outbox = Some(settled(
                flushed.remaining,
                flushed.oldest_remaining,
                flushed.last_key.clone(),
                (flushed.delivered, flushed.duplicate, flushed.set_aside),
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
        phase: if remaining == 0 {
            OutboxPhase::Clear
        } else {
            OutboxPhase::Queued
        },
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
