//! The message-to-turn policy: a message sent to a session (terminal or
//! driven) whose run is open becomes a turn queued on that run.
//!
//! Its command is keyed by the kernel from this policy's `NAME` and the
//! `MessageSent` it answers, so a resend of the event queues nothing more. A
//! refusal (the run ended, a turn is in flight) is translated into the
//! session's `RecordTurnRefused`; the message stays pending on the session, and
//! a later run or the next prompt hook delivers it.

use angzarr_embedded::coded_diagnostic::Report;
use angzarr_embedded::markup::{
    no_refusal_handler, pack_message, Commands, Policy, PolicyContext, Refused,
};
use angzarr_embedded::{Any, Payload as _, Registry};
use runs::{run_root, QueueTurn, Requester, RunAggregate, TurnDelivery};
use sessions::{
    runner_hosts, Delivery, Face, MessageSent, RecordTurnRefused, SessionAggregate, SessionEvent,
    SessionRef,
};

/// `MessageSent` on a session → `QueueTurn` on its run.
pub(crate) struct MessageToTurn;

impl Policy for MessageToTurn {
    const NAME: &'static str = "ctxloom-policies::message_to_turn";
    type Source = SessionAggregate;
    type Target = RunAggregate;

    fn on_event(
        &self,
        event: &Any,
        ctx: &PolicyContext,
    ) -> Result<Option<Commands<RunAggregate>>, Report> {
        let SessionEvent::MessageSent(sent) =
            SessionEvent::from_any(event).map_err(|e| Report::of(&e))?
        else {
            return Ok(None);
        };
        let session = ctx.source_root().to_string();
        Ok(turn_for(&sent, &session)
            .map(|(incarnation, turn)| Commands::none().to(run_root(&session, incarnation), turn)))
    }

    fn on_refused(&self, refused: &Refused) -> Result<Any, Report> {
        Self::refusal_answer(refused).ok_or_else(|| no_refusal_handler(refused))
    }
}

impl MessageToTurn {
    /// A refused turn answered as the session's `RecordTurnRefused`, naming
    /// the message, the run that refused and its typed refusal. `None` for a
    /// refusal of a command that is not a turn of one message.
    pub(crate) fn refusal_answer(refused: &Refused) -> Option<Any> {
        let turn = refused.command::<QueueTurn>()?;
        let message_id = turn.message_ids.first()?.clone();
        let run = refused
            .delivery()
            .cover
            .as_ref()?
            .root
            .as_ref()?
            .to_string();
        let reason = refused
            .refusal_object()?
            .type_url
            .rsplit('.')
            .next()?
            .to_string();
        Some(pack_message(&RecordTurnRefused {
            message_id,
            run,
            reason,
            delivery: session_delivery(turn.delivery),
            sender: turn.requester.as_ref().map(|requester| SessionRef {
                project_id: requester.project_id.clone(),
                session: requester.session.clone(),
            }),
        }))
    }
}

/// Whether the run `sent` is for is hosted by a runner process: a terminal's
/// always, a driven session's when its engine is one a runner hosts. Another
/// engine's driven child stays on the daemon loop's delivery.
fn runner_hosted(sent: &MessageSent) -> bool {
    sent.face != Face::Driven || runner_hosts(&sent.engine)
}

/// The run (its incarnation) and the turn `sent` owes: a message with a run
/// open on a runner-hosted session.
fn turn_for(sent: &MessageSent, session: &str) -> Option<(u32, QueueTurn)> {
    (sent.run > 0 && runner_hosted(sent)).then(|| {
        (
            sent.run,
            QueueTurn {
                prompt_ref: String::new(),
                resume: false,
                message_ids: vec![sent.message_id.clone()],
                delivery: turn_delivery(sent.delivery),
                requester: sent.sender.as_ref().map(|sender| Requester {
                    project_id: sender.project_id.clone(),
                    session: sender.session.clone(),
                }),
                session: session.to_string(),
            },
        )
    })
}

/// The runs domain's name for the delivery the sessions domain recorded: each
/// domain keeps its own enum over the shared wire type.
pub(crate) fn turn_delivery(delivery: Delivery) -> TurnDelivery {
    match delivery {
        Delivery::Wake => TurnDelivery::Wake,
        Delivery::Steer => TurnDelivery::Steer,
        Delivery::Interrupt => TurnDelivery::Interrupt,
        Delivery::Urgent => TurnDelivery::Urgent,
    }
}

/// The sessions domain's name for the delivery a turn carries: the inverse of
/// [`turn_delivery`].
pub(crate) fn session_delivery(delivery: TurnDelivery) -> Delivery {
    match delivery {
        TurnDelivery::Wake => Delivery::Wake,
        TurnDelivery::Steer => Delivery::Steer,
        TurnDelivery::Interrupt => Delivery::Interrupt,
        TurnDelivery::Urgent => Delivery::Urgent,
    }
}

/// Registers this module's policies on `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry
        .policy(MessageToTurn)
        .expect("the message-to-turn policy registers once");
}

#[cfg(test)]
#[path = "message_turn.test.rs"]
pub(crate) mod tests;
