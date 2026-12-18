//! What the session holds of the messages and clears it owes a run: the
//! messages sent and not yet handed to a run (`unhanded`), the clears owed,
//! and what is handed over once an incarnation's run is enqueued.

use crate::{
    HandRefused, HandRefusedRefused, RecordTurnRefused, RefusedTurn, SessionEvent, SessionState,
};

/// What a run's refusal of a message's turn records: the refusal, for a
/// message the session does not already hold unhanded; nothing for one held for a run
/// already, because the refusal then means nothing. A refusal puts the message back in `unhanded`, unless the run's
/// feed gave it up: that message is undeliverable and is held for no run.
pub(crate) fn turn_refused(held: &SessionState, fact: &RecordTurnRefused) -> Option<HandRefused> {
    held.unhanded
        .iter()
        .all(|m| m.message_id != fact.message_id)
        .then(|| HandRefused {
            refused: HandRefusedRefused::Turn(RefusedTurn {
                message_id: fact.message_id.clone(),
                run: fact.run.clone(),
                reason: fact.reason.clone(),
                delivery: fact.delivery,
                sender: fact.sender.clone(),
                undeliverable: fact.undeliverable,
                retry: fact.retry,
            }),
        })
}

/// The message `id` is owed a run: kept once, in the order it became so.
pub(crate) fn unhand(
    state: &mut SessionState,
    id: &str,
    delivery: crate::Delivery,
    sender: Option<&crate::SessionRef>,
    retry: bool,
) {
    if state.unhanded.iter().all(|held| held.message_id != id) {
        state.unhanded.push(crate::UnhandedMessage {
            message_id: id.to_string(),
            delivery,
            sender: sender.cloned(),
            retry,
        });
    }
}

/// Whether the session has seen the run of incarnation `run` enqueued: the
/// only run it hands anything to.
pub(crate) fn enqueued(held: &SessionState, run: u32) -> bool {
    held.run_enqueued == Some(run)
}

/// The enqueue of the open incarnation's run, seen: recorded once; nothing for another
/// incarnation or one already seen.
pub(crate) fn run_enqueued_seen(
    held: &SessionState,
    fact: &crate::RecordRunEnqueued,
) -> Option<crate::RunEnqueuedSeen> {
    (held.open_incarnation == Some(fact.incarnation) && !enqueued(held, fact.incarnation))
        .then_some(crate::RunEnqueuedSeen {
            incarnation: fact.incarnation,
        })
}

/// What the session hands the run of incarnation `run` now, as `HandedOver`:
/// the clears it owes and, unless a clear or a restart is owed, everything it
/// holds unhanded. None when it owes nothing, or when it has not seen that run
/// enqueued (a run that does not exist takes nothing). Messages are held back
/// by a restart (the run that will take them is the restart's) and by a clear
/// (it goes before anything handed).
pub(crate) fn handed_over(held: &SessionState, run: u32) -> Option<crate::HandedOver> {
    if !enqueued(held, run) {
        return None;
    }
    let messages = if held.restart_owed.is_none() && held.clears_owed.is_empty() {
        held.unhanded.clone()
    } else {
        Vec::new()
    };
    (!messages.is_empty() || !held.clears_owed.is_empty()).then(|| crate::HandedOver {
        run,
        engine: held.engine.clone(),
        messages,
        clear_ids: held.clears_owed.clone(),
    })
}

/// `event` folded into the session's owed messages and clears.
pub(crate) fn apply(state: &mut SessionState, event: &SessionEvent) {
    match event {
        SessionEvent::RunEnqueuedSeen(seen) => state.run_enqueued = Some(seen.incarnation),
        SessionEvent::ClearRequested(asked) => state.clears_owed.push(asked.clear_id.clone()),
        SessionEvent::ClearHanded(handed) => state.clears_owed.retain(|id| *id != handed.clear_id),
        SessionEvent::MessageSent(sent) => {
            // No run to take it: it waits for the next. A settled message was
            // consumed outside this stream, so only a primary holds it; a child
            // is never handed its history again.
            if sent.run == 0 && (!sent.settled || state.owner.is_none()) {
                unhand(
                    state,
                    &sent.message_id,
                    sent.delivery,
                    sent.sender.as_ref(),
                    false,
                );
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
        // The launch's first task: held for the first run as a wake from the
        // user, and among the messages the session has taken, as a sent one
        // is. It is no message of the stream, so no `MessageSent` follows.
        SessionEvent::AgentLaunched(launched) if !launched.first_task.is_empty() => {
            unhand(
                state,
                &launched.first_task,
                crate::Delivery::Wake,
                None,
                false,
            );
            if !state.sent_messages.contains(&launched.first_task) {
                state.sent_messages.push(launched.first_task.clone());
            }
        }
        SessionEvent::HandRefused(HandRefused {
            refused: HandRefusedRefused::Turn(refused),
        }) if !refused.undeliverable => {
            unhand(
                state,
                &refused.message_id,
                refused.delivery,
                refused.sender.as_ref(),
                refused.retry,
            );
        }
        SessionEvent::HandedOver(handed) => {
            let ids: Vec<&str> = handed
                .messages
                .iter()
                .map(|m| m.message_id.as_str())
                .collect();
            state
                .unhanded
                .retain(|held| !ids.contains(&held.message_id.as_str()));
        }
        _ => {}
    }
}

/// Whether a wake is offered the session: it has an engine, whose run's feed
/// holds a message's turn until a client attaches and resumes, so acceptance
/// does not depend on a client being attached. A session the mint named no
/// engine is not taken for one with the default engine.
pub fn wakeable(held: &SessionState) -> bool {
    !held.engine.is_empty()
}
