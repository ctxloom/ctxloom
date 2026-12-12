//! The hand-over policies: what a session holds unhanded reaches its run as
//! turns.
//!
//! `PendingHanded` names the run and the messages the session hands it, each
//! with its delivery and sender, so this policy reads nothing: it queues one
//! turn per message, in the order the session held them. Each command is keyed
//! by the kernel from this policy's `NAME`, the `PendingHanded` it answers and
//! the message's index, so a redelivery queues nothing more. A refusal (the
//! run ended, a turn is in flight) is the session's `RecordTurnRefused`, which
//! returns the message to the session's unhanded list for the next hand-over.
//!
//! A turn's end, or the enqueue of the run, on a runner-hosted run is the other
//! trigger: it tells the session, as a fact, to hand over what it still holds.

use angzarr_embedded::coded_diagnostic::Report;
use angzarr_embedded::markup::{no_refusal_handler, Commands, Policy, PolicyContext, Refused};
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::{Any, Payload as _, Registry};
use runs::{run_root, QueueTurn, Requester, RunAggregate, RunEvent};
use sessions::{
    parse_id, runner_hosts, PendingHanded, RecordRunTurnEnded, SessionAggregate, SessionEvent,
    UnhandedMessage,
};

use crate::message_turn::{turn_delivery, MessageToTurn};

/// `PendingHanded` on a session → one `QueueTurn` per message on its run.
pub(crate) struct HandedToTurns;

impl Policy for HandedToTurns {
    const NAME: &'static str = "ctxloom-policies::handed_to_turns";
    type Source = SessionAggregate;
    type Target = RunAggregate;

    fn on_event(
        &self,
        event: &Any,
        ctx: &PolicyContext,
    ) -> Result<Option<Commands<RunAggregate>>, Report> {
        let SessionEvent::PendingHanded(handed) =
            SessionEvent::from_any(event).map_err(|e| Report::of(&e))?
        else {
            return Ok(None);
        };
        Ok(turns_for(&handed, &ctx.source_root().to_string()))
    }

    fn on_refused(&self, refused: &Refused) -> Result<Any, Report> {
        MessageToTurn::refusal_answer(refused).ok_or_else(|| no_refusal_handler(refused))
    }
}

/// The turns `handed` owes its run: none for an engine no runner hosts (the
/// daemon loop delivers those) or a run that names none.
fn turns_for(handed: &PendingHanded, session: &str) -> Option<Commands<RunAggregate>> {
    if !runner_hosts(&handed.engine) || handed.run == 0 || handed.messages.is_empty() {
        return None;
    }
    let root = run_root(session, handed.run);
    Some(
        handed
            .messages
            .iter()
            .fold(Commands::none(), |commands, held| {
                commands.to(root.clone(), turn_of(held, session))
            }),
    )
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

/// A turn's end on a run → `RecordRunTurnEnded` on its session.
pub(crate) struct TurnEndToHandOver;

impl Policy for TurnEndToHandOver {
    const NAME: &'static str = "ctxloom-policies::turn_end_hand_over";
    type Source = RunAggregate;
    type Target = SessionAggregate;

    fn on_event(
        &self,
        event: &Any,
        _ctx: &PolicyContext,
    ) -> Result<Option<Commands<SessionAggregate>>, Report> {
        let event = RunEvent::from_any(event).map_err(|e| Report::of(&e))?;
        Ok(told(&event).map(|(root, fact)| Commands::none().fact(root, fact)))
    }
}

/// The session's stream and the fact it is told when `event` ends a turn of a
/// runner-hosted run; none for any other event, an engine no runner hosts, or
/// a run that names no session.
fn told(event: &RunEvent) -> Option<(Uuid, RecordRunTurnEnded)> {
    let (session, engine) = match event {
        RunEvent::TurnCompletedRecorded(e) => (&e.session, &e.engine),
        RunEvent::TurnFailedRecorded(e) => (&e.session, &e.engine),
        RunEvent::TurnInterrupted(e) => (&e.session, &e.engine),
        // The run's enqueue is the first thing that can take a turn: what the
        // session holds (a launch's prompt, refused `NoRun` before it) is
        // handed now.
        RunEvent::RunEnqueued(e) => (&e.session, &e.engine),
        _ => return None,
    };
    let session = parse_id(session).ok()?;
    runner_hosts(engine).then(|| (Uuid::from_bytes(*session.as_bytes()), RecordRunTurnEnded {}))
}

/// Registers this module's policies on `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry
        .policy(HandedToTurns)
        .expect("the handed-to-turns policy registers once");
    registry
        .policy(TurnEndToHandOver)
        .expect("the turn-end hand-over policy registers once");
}

#[cfg(test)]
#[path = "hand_over.test.rs"]
mod tests;
