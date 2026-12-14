//! The terminal wake's journal on the session (owner ruling 2026-11-18): a
//! primary terminal session's ctxloom MCP server posts a wake on its engine's
//! messaging socket, a best-effort nudge. The session's pending messages are
//! the truth; the wake only starts the turn whose prompt's hook delivers
//! them. One wake is outstanding at a time; a wake not answered in time is
//! disarmed (the messages wait for the next prompt); a prompt that is the
//! wake line redeems it. A disarm and a redeem of one wake race: whichever
//! comes second records nothing that changes the outcome, and either order
//! ends with the wake answered when its turn did start.

use crate::{
    live, DeliverMessages, DisarmWake, IssueWake, MessagesDelivered, RecordTurnRefused,
    RecordWatchClosed, RecordWatchOpened, SessionEvent, SessionRejection, SessionState,
    TurnRefused, WakeDisarmed, WakeIssued, WakeRedeemed, WatchClosed, WatchOpened,
};

/// What a wake's issue records: refused on a closed session and while
/// another wake is outstanding.
pub(crate) fn wake_issued(
    held: &SessionState,
    issue: &IssueWake,
) -> Result<WakeIssued, SessionRejection> {
    let held = live(held)?;
    if held.closed {
        return Err(SessionRejection::SessionClosed {
            harp: held.harp.clone(),
        });
    }
    if !held.wake_outstanding.is_empty() {
        return Err(SessionRejection::WakeOutstanding {
            nonce: held.wake_outstanding.clone(),
        });
    }
    Ok(WakeIssued {
        nonce: issue.nonce.clone(),
        woken: issue.woken.clone(),
    })
}

/// What a disarm records: the outstanding wake `disarm` names, disarmed;
/// nothing for any other.
pub(crate) fn wake_disarmed(
    held: &SessionState,
    disarm: &DisarmWake,
) -> Result<Option<WakeDisarmed>, SessionRejection> {
    let held = live(held)?;
    let outstanding = !disarm.nonce.is_empty() && held.wake_outstanding == disarm.nonce;
    Ok(outstanding.then(|| WakeDisarmed {
        nonce: disarm.nonce.clone(),
    }))
}

/// What a delivery records: the messages delivered, if any (each id still
/// pending, so a message is delivered ONCE whatever asks again: two hooks
/// within one round both read it pending, and the second records nothing
/// of it), and the wake its prompt redeemed, when its nonce is the
/// outstanding wake's or the last unanswered one's (a turn that came after
/// its wake was disarmed).
pub(crate) fn delivered(
    held: &SessionState,
    deliver: &DeliverMessages,
) -> Result<(Option<MessagesDelivered>, Option<WakeRedeemed>), SessionRejection> {
    let held = live(held)?;
    let nonce = deliver.wake_nonce.as_str();
    let answers =
        !nonce.is_empty() && (held.wake_outstanding == nonce || held.wake_unanswered == nonce);
    let pending: Vec<String> = deliver
        .message_ids
        .iter()
        .filter(|id| held.pending_messages.contains(id))
        .cloned()
        .collect();
    let messages = (!pending.is_empty()).then_some(MessagesDelivered {
        message_ids: pending,
    });
    let redeemed = answers.then(|| WakeRedeemed {
        nonce: nonce.to_string(),
    });
    Ok((messages, redeemed))
}

/// What a run's refusal of a message's turn records: the refusal, for a
/// message still pending on a live session; nothing for any other (never
/// sent, or delivered already), because the refusal then means nothing. The
/// message stays pending either way: the refusal does not deliver it.
pub(crate) fn turn_refused(held: &SessionState, fact: &RecordTurnRefused) -> Option<TurnRefused> {
    (live(held).is_ok() && held.pending_messages.contains(&fact.message_id)).then(|| TurnRefused {
        message_id: fact.message_id.clone(),
        run: fact.run.clone(),
        reason: fact.reason.clone(),
        delivery: fact.delivery,
        sender: fact.sender.clone(),
    })
}

/// The message `id` is owed a run: kept once, in the order it became so.
pub(crate) fn unhand(
    state: &mut SessionState,
    id: &str,
    delivery: crate::Delivery,
    sender: Option<&crate::SessionRef>,
) {
    if state.unhanded.iter().all(|held| held.message_id != id) {
        state.unhanded.push(crate::UnhandedMessage {
            message_id: id.to_string(),
            delivery,
            sender: sender.cloned(),
        });
    }
}

/// The clears the session owes, handed to the run of incarnation `run` to
/// queue; none when it owes none.
pub(crate) fn clears_due(held: &SessionState, run: u32) -> Option<crate::ClearsDue> {
    (!held.clears_owed.is_empty()).then(|| crate::ClearsDue {
        run,
        engine: held.engine.clone(),
        clear_ids: held.clears_owed.clone(),
    })
}

/// What the session hands the run of incarnation `run` now: everything it
/// holds unhanded, as `PendingHanded`; none when it holds nothing, or a
/// restart or a clear is owed (the run that will take the messages is the
/// restart's, and a clear goes before anything handed).
pub(crate) fn handed(held: &SessionState, run: u32) -> Option<crate::PendingHanded> {
    (!held.unhanded.is_empty() && held.restart_owed.is_none() && held.clears_owed.is_empty()).then(
        || crate::PendingHanded {
            run,
            engine: held.engine.clone(),
            messages: held.unhanded.clone(),
        },
    )
}

/// `event` folded into the session's wake.
pub(crate) fn apply(state: &mut SessionState, event: &SessionEvent) {
    match event {
        SessionEvent::ClearRequested(asked) => state.clears_owed.push(asked.clear_id.clone()),
        SessionEvent::ClearHanded(handed) => state.clears_owed.retain(|id| *id != handed.clear_id),
        SessionEvent::WakeIssued(issued) => {
            state.wake_outstanding = issued.nonce.clone();
            state.wake_unanswered.clear();
            for id in &issued.woken {
                if !state.woken.contains(id) {
                    state.woken.push(id.clone());
                }
            }
        }
        SessionEvent::WakeDisarmed(disarmed) => {
            state.wake_outstanding.clear();
            state.wake_unanswered = disarmed.nonce.clone();
        }
        SessionEvent::WakeRedeemed(_) => {
            state.wake_outstanding.clear();
            state.wake_unanswered.clear();
        }
        SessionEvent::MessageSent(sent) => {
            if !state.pending_messages.contains(&sent.message_id) {
                state.pending_messages.push(sent.message_id.clone());
            }
            // No run to take it: it waits for the next. A settled message (an
            // older build's) was consumed outside this stream, so only a
            // primary holds it, for its own `MessagesDelivered` to remove; a
            // child is never handed its history again.
            if sent.run == 0 && (!sent.settled || state.owner.is_none()) {
                unhand(state, &sent.message_id, sent.delivery, sent.sender.as_ref());
            }
            if !state.sent_messages.contains(&sent.message_id) {
                state.sent_messages.push(sent.message_id.clone());
            }
            if let (Some(from), Some(turn)) = (&sent.sender, &sent.sender_turn) {
                let heard = crate::ChildTurn {
                    session: from.session.clone(),
                    incarnation: turn.incarnation,
                    turn: turn.turn,
                };
                if !state.heard_in.contains(&heard) {
                    state.heard_in.push(heard);
                }
            }
        }
        SessionEvent::MessagesDelivered(delivered) => {
            state
                .pending_messages
                .retain(|id| !delivered.message_ids.contains(id));
            state
                .unhanded
                .retain(|held| !delivered.message_ids.contains(&held.message_id));
            state.woken.retain(|id| !delivered.message_ids.contains(id));
        }
        SessionEvent::TurnRefused(refused) => {
            unhand(
                state,
                &refused.message_id,
                refused.delivery,
                refused.sender.as_ref(),
            );
        }
        SessionEvent::PendingHanded(handed) => {
            let ids: Vec<&str> = handed
                .messages
                .iter()
                .map(|m| m.message_id.as_str())
                .collect();
            state
                .unhanded
                .retain(|held| !ids.contains(&held.message_id.as_str()));
        }
        SessionEvent::WatchOpened(opened) => {
            if !state.watchers.contains(&opened.watcher) {
                state.watchers.push(opened.watcher.clone());
            }
        }
        SessionEvent::WatchClosed(closed) => state.watchers.retain(|w| *w != closed.watcher),
        _ => {}
    }
}

/// Whether a wake is offered the session: a watch of it is recorded open (the
/// terminal wake), or it has an engine, whose run's feed holds a message's
/// turn until a client attaches and resumes, so acceptance does not depend on
/// a client being attached. A session the mint named no engine is not taken
/// for one with the default engine.
pub fn wakeable(held: &SessionState) -> bool {
    !held.watchers.is_empty() || !held.engine.is_empty()
}

/// What a watch's opening records: once per watcher, on a live session.
pub(crate) fn watch_opened(held: &SessionState, fact: &RecordWatchOpened) -> Option<WatchOpened> {
    let open = held.watchers.contains(&fact.watcher);
    (live(held).is_ok() && !open && !fact.watcher.is_empty()).then(|| WatchOpened {
        watcher: fact.watcher.clone(),
    })
}

/// What a watch's end records: the close of a watcher that holds one open.
pub(crate) fn watch_closed(held: &SessionState, fact: &RecordWatchClosed) -> Option<WatchClosed> {
    held.watchers.contains(&fact.watcher).then(|| WatchClosed {
        watcher: fact.watcher.clone(),
        cause: fact.cause.clone(),
    })
}

#[cfg(test)]
#[path = "wake.test.rs"]
mod tests;
