//! The hand-over policies: what a session holds unhanded reaches its run as
//! turns.
//!
//! `HandedOver` names the run, the clears the session hands it and the messages
//! with their delivery and sender, so this policy reads nothing: it queues each
//! clear, then one turn per message, in the order the session held them. Each
//! command is keyed by the kernel from this policy, the `HandedOver` it answers
//! and its index, so a redelivery queues nothing more. A refused turn (the run
//! ended) is the session's `RecordTurnRefused`, which returns the message to the
//! session's unhanded list for the next hand-over; a refused clear is its
//! `RecordClearRefused`.
//!
//! The enqueue of the run is the other trigger: it tells the session, as a fact, to hand over
//! what it holds. The session hands a run only after it has seen that run enqueued, and each
//! message is handed once: a turn's end hands nothing.

use angzarr_embedded::markup::{Outputs, Refused};
use angzarr_embedded::v1::Uuid;
use runs::{run_root, FeedGaveUp, QueueClear, QueueTurn, Requester, RunEnqueued, RunRoot};
use sessions::{
    parse_id, HandedOver, RecordClearRefused, RecordRunEnqueued, RecordTurnRefused, SessionRef,
    SessionRoot, UnhandedMessage,
};

use crate::domain::{
    AggregateRoot, Bug, GaveUpToSessionPolicy, GaveUpToSessionPolicySends, HandedOverPolicy,
    HandedOverPolicyCommand, HandedOverPolicyRefusal, HandedOverPolicyRefusalSends,
    HandedOverPolicySends, PolicyContext, TurnEndToHandOverPolicy, TurnEndToHandOverPolicySends,
};
use crate::message_turn::{session_delivery, turn_delivery, turn_refused};

/// `HandedOver` on a session → one `QueueClear` per clear, then one `QueueTurn`
/// per message, on its run, where the run feed orders each with the turns. Each
/// is keyed by the kernel from this policy, the event and its index, and the
/// run queues one clear id once, so a hand-over repeated at the next trigger
/// queues nothing more. A run that cannot take a turn or a clear (not enqueued,
/// ended) refuses it, and the session records the refusal: a turn's message
/// and a clear stay owed for the next hand-over.
#[derive(Clone, Debug, Default)]
pub struct HandedOverToRun;

impl HandedOverPolicy for HandedOverToRun {
    fn handed_over(
        &self,
        handed: &HandedOver,
        ctx: &PolicyContext,
    ) -> Result<Outputs<HandedOverPolicySends>, Bug> {
        Ok(queued_for(handed, &ctx.source_root().to_string()))
    }

    fn refused(
        &self,
        command: HandedOverPolicyCommand,
        refusal: HandedOverPolicyRefusal,
        ctx: &Refused,
    ) -> Result<Outputs<HandedOverPolicyRefusalSends>, Bug> {
        Ok(match command {
            HandedOverPolicyCommand::QueueTurn(turn) => {
                let reason = match refusal {
                    HandedOverPolicyRefusal::RunIsEnded(_) => "RunIsEnded",
                    HandedOverPolicyRefusal::NoRun(_) => "NoRun",
                };
                turn_refused(&turn, reason, ctx)
            }
            HandedOverPolicyCommand::QueueClear(clear) => Outputs::new().send_to(
                SessionRoot::of(ctx.source_root()),
                RecordClearRefused {
                    clear_id: clear.clear_id,
                },
            ),
        })
    }
}

/// What `handed` owes its run: nothing for a run it names none.
fn queued_for(handed: &HandedOver, session: &str) -> Outputs<HandedOverPolicySends> {
    if handed.run == 0 {
        return Outputs::new();
    }
    let root = run_root(session, handed.run);
    let outputs = (handed.clear_ids.iter()).fold(Outputs::new(), |outputs, id| {
        outputs.send_to(
            RunRoot::of(root.clone()),
            QueueClear {
                clear_id: id.clone(),
                session: session.to_string(),
            },
        )
    });
    (handed.messages.iter()).fold(outputs, |outputs, held| {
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
        retry: held.retry,
    }
}

/// `FeedGaveUp` on a run → one `RecordTurnRefused` per message on its session, marked
/// undeliverable: the engine refused them too often, so the session records each as a terminal
/// outcome, with the delivery and sender it came with, and never hands it to a run again.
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
                undeliverable: true,
                retry: owed.retry,
            },
        )
    })
}

/// Why the session records a message undeliverable: the engine refused it too often.
const GAVE_UP: &str = "FeedGaveUp";

/// The enqueue of a run → `RecordRunEnqueued` on its session: the first moment the run can
/// take a turn, so the session hands it what it holds. A turn's end hands nothing: each message
/// is handed once.
#[derive(Clone, Debug, Default)]
pub struct TurnEndToHandOver;

impl TurnEndToHandOverPolicy for TurnEndToHandOver {
    fn run_enqueued(
        &self,
        event: &RunEnqueued,
        _ctx: &PolicyContext,
    ) -> Result<Outputs<TurnEndToHandOverPolicySends>, Bug> {
        Ok(match told(event) {
            Some((root, fact)) => Outputs::new().send_to(SessionRoot::of(root), fact),
            None => Outputs::new(),
        })
    }
}

/// The session's stream and the fact it is told when `event` enqueues its run; none for a run
/// that names no session.
fn told(event: &RunEnqueued) -> Option<(Uuid, RecordRunEnqueued)> {
    let session = parse_id(&event.session).ok()?;
    Some((
        Uuid::from_bytes(*session.as_bytes()),
        RecordRunEnqueued {
            incarnation: event.incarnation,
        },
    ))
}

#[cfg(test)]
#[path = "hand_over.test.rs"]
mod tests;
