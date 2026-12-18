//! The message-to-turn policy: a message sent to a session (terminal or
//! driven) whose run the session has seen enqueued becomes a turn queued on that run.
//!
//! Its command is keyed by the kernel from this policy and the `MessageSent` it
//! answers, so a resend of the event queues nothing more. A refusal (the run
//! ended) is translated into the session's `RecordTurnRefused`; the message
//! stays pending on the session, and the next run's enqueue hands it. The
//! prompt hook carries no message.

use angzarr_embedded::markup::{Outputs, Refused};
use runs::{run_root, QueueTurn, Requester, RunRoot, TurnDelivery};
use sessions::{Delivery, MessageSent, RecordTurnRefused, SessionRef, SessionRoot};

use crate::domain::{
    AggregateRoot, Bug, MessageToTurnPolicy, MessageToTurnPolicyCommand,
    MessageToTurnPolicyRefusal, MessageToTurnPolicyRefusalSends, MessageToTurnPolicySends,
    PolicyContext,
};

/// `MessageSent` on a session → `QueueTurn` on its run.
#[derive(Clone, Debug, Default)]
pub struct MessageToTurn;

impl MessageToTurnPolicy for MessageToTurn {
    fn message_sent(
        &self,
        sent: &MessageSent,
        ctx: &PolicyContext,
    ) -> Result<Outputs<MessageToTurnPolicySends>, Bug> {
        let session = ctx.source_root().to_string();
        Ok(match turn_for(sent, &session) {
            Some((incarnation, turn)) => {
                Outputs::new().send_to(RunRoot::of(run_root(&session, incarnation)), turn)
            }
            None => Outputs::new(),
        })
    }

    fn refused(
        &self,
        command: MessageToTurnPolicyCommand,
        refusal: MessageToTurnPolicyRefusal,
        ctx: &Refused,
    ) -> Result<Outputs<MessageToTurnPolicyRefusalSends>, Bug> {
        let MessageToTurnPolicyCommand::QueueTurn(turn) = command;
        let reason = match refusal {
            MessageToTurnPolicyRefusal::RunIsEnded(_) => "RunIsEnded",
            MessageToTurnPolicyRefusal::NoRun(_) => "NoRun",
        };
        Ok(turn_refused(&turn, reason, ctx))
    }
}

/// A refused turn answered as the session's `RecordTurnRefused`, naming the message, the run
/// that refused and why (the refusal's type name), on the session whose event it reacted to.
/// Nothing for a turn of no message.
pub(crate) fn turn_refused<M>(turn: &QueueTurn, reason: &str, ctx: &Refused) -> Outputs<M>
where
    M: angzarr_embedded::markup::Sends<RecordTurnRefused>,
{
    let Some(message_id) = turn.message_ids.first().cloned() else {
        return Outputs::new();
    };
    let run = ctx
        .command_book()
        .cover
        .as_ref()
        .and_then(|cover| cover.root.as_ref())
        .map(ToString::to_string)
        .unwrap_or_default();
    Outputs::new().send_to(
        SessionRoot::of(ctx.source_root()),
        RecordTurnRefused {
            message_id,
            run,
            reason: reason.to_string(),
            delivery: session_delivery(turn.delivery),
            sender: turn.requester.as_ref().map(|requester| SessionRef {
                project_id: requester.project_id.clone(),
                session: requester.session.clone(),
            }),
            undeliverable: false,
            retry: turn.retry,
        },
    )
}

/// The run (its incarnation) and the turn `sent` owes: a message with a run
/// open on a runner-hosted session.
fn turn_for(sent: &MessageSent, session: &str) -> Option<(u32, QueueTurn)> {
    (sent.run > 0).then(|| {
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
                retry: false,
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

#[cfg(test)]
#[path = "message_turn.test.rs"]
pub(crate) mod tests;
