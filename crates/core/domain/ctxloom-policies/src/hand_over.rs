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
use angzarr_embedded::markup::{
    no_refusal_handler, pack_message, Commands, Policy, PolicyContext, Refused,
};
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::{Any, Payload as _, Registry};
use runs::{run_root, QueueClear, QueueTurn, Requester, RunAggregate, RunEvent};
use sessions::{
    parse_id, runner_hosts, ClearsDue, PendingHanded, RecordClearRefused, RecordRunTurnEnded,
    RecordTurnRefused, SessionAggregate, SessionEvent, UnhandedMessage,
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

/// `ClearsDue` on a session → one `QueueClear` per clear on its run, where the
/// run feed orders it with the turns. Each is keyed by the kernel from this
/// policy's `NAME`, the event and the clear's index, and the run queues one
/// clear id once, so a clear handed again at the next trigger queues nothing
/// more. A run that cannot take it yet (not enqueued, ended) refuses, and the
/// session records the clear refused; its next hand-over hands it again.
pub(crate) struct ClearsToQueue;

impl Policy for ClearsToQueue {
    const NAME: &'static str = "ctxloom-policies::clears_to_queue";
    type Source = SessionAggregate;
    type Target = RunAggregate;

    fn on_event(
        &self,
        event: &Any,
        ctx: &PolicyContext,
    ) -> Result<Option<Commands<RunAggregate>>, Report> {
        let SessionEvent::ClearsDue(due) =
            SessionEvent::from_any(event).map_err(|e| Report::of(&e))?
        else {
            return Ok(None);
        };
        let session = ctx.source_root().to_string();
        Ok(clears_for(&due, &session))
    }

    fn on_refused(&self, refused: &Refused) -> Result<Any, Report> {
        let clear = refused
            .command::<QueueClear>()
            .ok_or_else(|| no_refusal_handler(refused))?;
        Ok(pack_message(&RecordClearRefused {
            clear_id: clear.clear_id.clone(),
        }))
    }
}

/// The clears `due` owes its run: none for an engine no runner hosts or a run
/// it names none.
fn clears_for(due: &ClearsDue, session: &str) -> Option<Commands<RunAggregate>> {
    if !runner_hosts(&due.engine) || due.run == 0 || due.clear_ids.is_empty() {
        return None;
    }
    let root = run_root(session, due.run);
    Some(due.clear_ids.iter().fold(Commands::none(), |commands, id| {
        commands.to(
            root.clone(),
            QueueClear {
                clear_id: id.clone(),
                session: session.to_string(),
            },
        )
    }))
}

/// `FeedGaveUp` on a run → one `RecordTurnRefused` per message on its session:
/// the engine refused them too often, so the session holds them as a new
/// delivery, with the delivery and sender they came with, handed to the run at
/// its next hand-over under a new key.
pub(crate) struct GaveUpToSession;

impl Policy for GaveUpToSession {
    const NAME: &'static str = "ctxloom-policies::gave_up_to_session";
    type Source = RunAggregate;
    type Target = SessionAggregate;

    fn on_event(
        &self,
        event: &Any,
        ctx: &PolicyContext,
    ) -> Result<Option<Commands<SessionAggregate>>, Report> {
        let RunEvent::FeedGaveUp(gave) = RunEvent::from_any(event).map_err(|e| Report::of(&e))?
        else {
            return Ok(None);
        };
        Ok(handed_back(&gave, &ctx.source_root().to_string()))
    }
}

/// The session's facts for what the run gave up; none for a session that is no
/// UUID.
fn handed_back(gave: &runs::FeedGaveUp, run: &str) -> Option<Commands<SessionAggregate>> {
    let session = parse_id(&gave.session).ok()?;
    let root = Uuid::from_bytes(*session.as_bytes());
    Some(
        gave.messages
            .iter()
            .fold(Commands::none(), |commands, owed| {
                commands.fact(
                    root.clone(),
                    RecordTurnRefused {
                        message_id: owed.message_id.clone(),
                        run: run.to_string(),
                        reason: GAVE_UP.to_string(),
                        delivery: crate::message_turn::session_delivery(owed.delivery),
                        sender: owed
                            .requester
                            .as_ref()
                            .map(|requester| sessions::SessionRef {
                                project_id: requester.project_id.clone(),
                                session: requester.session.clone(),
                            }),
                    },
                )
            }),
    )
}

/// Why the session holds a message again: the engine refused it too often.
const GAVE_UP: &str = "FeedGaveUp";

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
        .policy(GaveUpToSession)
        .expect("the gave-up policy registers once");
    registry
        .policy(ClearsToQueue)
        .expect("the clears-to-queue policy registers once");
    registry
        .policy(TurnEndToHandOver)
        .expect("the turn-end hand-over policy registers once");
}

#[cfg(test)]
#[path = "hand_over.test.rs"]
mod tests;
