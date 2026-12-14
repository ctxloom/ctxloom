//! The hand-over policies: what a session holds unhanded reaches its run as
//! turns.
//!
//! `PendingHanded` names the run and the messages the session hands it, each
//! with its delivery and sender, so this policy reads nothing: it queues one
//! turn per message, in the order the session held them. Each command is keyed
//! by the kernel from this policy, the `PendingHanded` it answers and the
//! message's index, so a redelivery queues nothing more. A refusal (the run
//! ended, a turn is in flight) is the session's `RecordTurnRefused`, which
//! returns the message to the session's unhanded list for the next hand-over.
//!
//! A turn's end, or the enqueue of the run, on a runner-hosted run is the other
//! trigger: it tells the session, as a fact, to hand over what it still holds.

use angzarr_embedded::markup::{Outputs, Refused};
use angzarr_embedded::v1::Uuid;
use runs::{
    run_root, FeedGaveUp, QueueClear, QueueTurn, Requester, RunEnqueued, RunEvent, RunRoot,
    TurnCompletedRecorded, TurnFailedRecorded, TurnInterrupted,
};
use sessions::{
    parse_id, ClearsDue, PendingHanded, RecordClearRefused, RecordRunTurnEnded, RecordTurnRefused,
    SessionRef, SessionRoot, UnhandedMessage,
};

use crate::domain::{
    AggregateRoot, Bug, ClearsToQueuePolicy, ClearsToQueuePolicyCommand,
    ClearsToQueuePolicyRefusal, ClearsToQueuePolicyRefusalSends, ClearsToQueuePolicySends,
    GaveUpToSessionPolicy, GaveUpToSessionPolicySends, HandedToTurnsPolicy,
    HandedToTurnsPolicyCommand, HandedToTurnsPolicyRefusal, HandedToTurnsPolicyRefusalSends,
    HandedToTurnsPolicySends, PolicyContext, TurnEndToHandOverPolicy, TurnEndToHandOverPolicySends,
};
use crate::message_turn::{session_delivery, turn_delivery, turn_refused};

/// `PendingHanded` on a session → one `QueueTurn` per message on its run.
#[derive(Clone, Debug, Default)]
pub struct HandedToTurns;

impl HandedToTurnsPolicy for HandedToTurns {
    fn pending_handed(
        &self,
        handed: &PendingHanded,
        ctx: &PolicyContext,
    ) -> Result<Outputs<HandedToTurnsPolicySends>, Bug> {
        Ok(turns_for(handed, &ctx.source_root().to_string()))
    }

    fn refused(
        &self,
        command: HandedToTurnsPolicyCommand,
        refusal: HandedToTurnsPolicyRefusal,
        ctx: &Refused,
    ) -> Result<Outputs<HandedToTurnsPolicyRefusalSends>, Bug> {
        let HandedToTurnsPolicyCommand::QueueTurn(turn) = command;
        let reason = match refusal {
            HandedToTurnsPolicyRefusal::RunIsEnded(_) => "RunIsEnded",
            HandedToTurnsPolicyRefusal::TurnInFlight(_) => "TurnInFlight",
            HandedToTurnsPolicyRefusal::NoRun(_) => "NoRun",
        };
        Ok(turn_refused(&turn, reason, ctx))
    }
}

/// The turns `handed` owes its run: none for a run that names none.
fn turns_for(handed: &PendingHanded, session: &str) -> Outputs<HandedToTurnsPolicySends> {
    if handed.run == 0 || handed.messages.is_empty() {
        return Outputs::new();
    }
    let root = run_root(session, handed.run);
    (handed.messages.iter()).fold(Outputs::new(), |outputs, held| {
        outputs.send_to(RunRoot::of(root.clone()), turn_of(held, session))
    })
}

fn turn_of(held: &UnhandedMessage, session: &str) -> QueueTurn {
    QueueTurn {
        prompt_ref: String::new(),
        resume: false,
        message_ids: vec![held.message_id.clone()],
        delivery: turn_delivery(held.delivery),
        requester: held.sender.as_ref().map(|sender| Requester {
            project_id: sender.project_id.clone(),
            session: sender.session.clone(),
        }),
        session: session.to_string(),
    }
}

/// `ClearsDue` on a session → one `QueueClear` per clear on its run, where the
/// run feed orders it with the turns. Each is keyed by the kernel from this
/// policy, the event and the clear's index, and the run queues one clear id
/// once, so a clear handed again at the next trigger queues nothing more. A run
/// that cannot take it yet (not enqueued, ended) refuses, and the session
/// records the clear refused; its next hand-over hands it again.
#[derive(Clone, Debug, Default)]
pub struct ClearsToQueue;

impl ClearsToQueuePolicy for ClearsToQueue {
    fn clears_due(
        &self,
        due: &ClearsDue,
        ctx: &PolicyContext,
    ) -> Result<Outputs<ClearsToQueuePolicySends>, Bug> {
        Ok(clears_for(due, &ctx.source_root().to_string()))
    }

    fn refused(
        &self,
        command: ClearsToQueuePolicyCommand,
        _refusal: ClearsToQueuePolicyRefusal,
        ctx: &Refused,
    ) -> Result<Outputs<ClearsToQueuePolicyRefusalSends>, Bug> {
        let ClearsToQueuePolicyCommand::QueueClear(clear) = command;
        Ok(Outputs::new().send_to(
            SessionRoot::of(ctx.source_root()),
            RecordClearRefused {
                clear_id: clear.clear_id,
            },
        ))
    }
}

/// The clears `due` owes its run: none for a run it names none.
fn clears_for(due: &ClearsDue, session: &str) -> Outputs<ClearsToQueuePolicySends> {
    if due.run == 0 || due.clear_ids.is_empty() {
        return Outputs::new();
    }
    let root = run_root(session, due.run);
    (due.clear_ids.iter()).fold(Outputs::new(), |outputs, id| {
        outputs.send_to(
            RunRoot::of(root.clone()),
            QueueClear {
                clear_id: id.clone(),
                session: session.to_string(),
            },
        )
    })
}

/// `FeedGaveUp` on a run → one `RecordTurnRefused` per message on its session:
/// the engine refused them too often, so the session holds them as a new
/// delivery, with the delivery and sender they came with, handed to the run at
/// its next hand-over under a new key.
#[derive(Clone, Debug, Default)]
pub struct GaveUpToSession;

impl GaveUpToSessionPolicy for GaveUpToSession {
    fn feed_gave_up(
        &self,
        gave: &FeedGaveUp,
        ctx: &PolicyContext,
    ) -> Result<Outputs<GaveUpToSessionPolicySends>, Bug> {
        Ok(handed_back(gave, &ctx.source_root().to_string()))
    }
}

/// The session's facts for what the run gave up; none for a session that is no
/// UUID.
fn handed_back(gave: &FeedGaveUp, run: &str) -> Outputs<GaveUpToSessionPolicySends> {
    let Ok(session) = parse_id(&gave.session) else {
        return Outputs::new();
    };
    let root = Uuid::from_bytes(*session.as_bytes());
    (gave.messages.iter()).fold(Outputs::new(), |outputs, owed| {
        outputs.send_to(
            SessionRoot::of(root.clone()),
            RecordTurnRefused {
                message_id: owed.message_id.clone(),
                run: run.to_string(),
                reason: GAVE_UP.to_string(),
                delivery: session_delivery(owed.delivery),
                sender: owed.requester.as_ref().map(|requester| SessionRef {
                    project_id: requester.project_id.clone(),
                    session: requester.session.clone(),
                }),
            },
        )
    })
}

/// Why the session holds a message again: the engine refused it too often.
const GAVE_UP: &str = "FeedGaveUp";

/// A turn's end on a run → `RecordRunTurnEnded` on its session.
#[derive(Clone, Debug, Default)]
pub struct TurnEndToHandOver;

impl TurnEndToHandOver {
    /// What the session is told when `event` ends a turn of its run or enqueues one.
    fn tell(event: &RunEvent) -> Result<Outputs<TurnEndToHandOverPolicySends>, Bug> {
        Ok(match told(event) {
            Some((root, fact)) => Outputs::new().send_to(SessionRoot::of(root), fact),
            None => Outputs::new(),
        })
    }
}

impl TurnEndToHandOverPolicy for TurnEndToHandOver {
    fn run_enqueued(
        &self,
        event: &RunEnqueued,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<TurnEndToHandOverPolicySends>, Bug> {
        Self::tell(&RunEvent::RunEnqueued(event.clone()))
    }

    fn turn_completed_recorded(
        &self,
        event: &TurnCompletedRecorded,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<TurnEndToHandOverPolicySends>, Bug> {
        Self::tell(&RunEvent::TurnCompletedRecorded(event.clone()))
    }

    fn turn_failed_recorded(
        &self,
        event: &TurnFailedRecorded,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<TurnEndToHandOverPolicySends>, Bug> {
        Self::tell(&RunEvent::TurnFailedRecorded(event.clone()))
    }

    fn turn_interrupted(
        &self,
        event: &TurnInterrupted,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<TurnEndToHandOverPolicySends>, Bug> {
        Self::tell(&RunEvent::TurnInterrupted(event.clone()))
    }
}

/// The session's stream and the fact it is told when `event` ends a turn of a
/// run or enqueues one; none for any other event or a run that names no
/// session.
fn told(event: &RunEvent) -> Option<(Uuid, RecordRunTurnEnded)> {
    let session = match event {
        RunEvent::TurnCompletedRecorded(e) => &e.session,
        RunEvent::TurnFailedRecorded(e) => &e.session,
        RunEvent::TurnInterrupted(e) => &e.session,
        // The run's enqueue is the first thing that can take a turn: what the
        // session holds (a launch's prompt, refused `NoRun` before it) is
        // handed now.
        RunEvent::RunEnqueued(e) => &e.session,
        _ => return None,
    };
    let session = parse_id(session).ok()?;
    Some((Uuid::from_bytes(*session.as_bytes()), RecordRunTurnEnded {}))
}

#[cfg(test)]
#[path = "hand_over.test.rs"]
mod tests;
