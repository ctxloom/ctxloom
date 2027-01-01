//! DefaultMessagesToRun: a message that the worker owes is posted to the run that is the present one, when it is accepted for it, and, for
//! each of them, when the run is passed all that is owed. The policy sees the event alone, which names the run. A run that refuses (it is
//! ending, or over) is told to the worker as a fact of its own, since angzarr lets a refusal answer only to the stream that the event came
//! from; the worker has the message still and asks for a start.

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use run_v2::domain::{PostMessage, RunIsOver, RunRoot};
use words_v2::domain::Item;
use worker_v2::domain::{MessageAccepted, MessagesPassedOn, RecordMessagesLeft};

use crate::domain::*;

#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultMessagesToRun;

type Said = Result<Outputs<MessagesToRunSends>, Bug>;

fn root(run: &str) -> RunRoot {
    RunRoot::of(Uuid::from_bytes(worker_rules::run_root(run)))
}

/// The command that posts one message to `run`: as the run holds it, and whether it was passed to a run before.
pub fn post(run: &str, message: &words_v2::domain::Message, passed_before: bool) -> PostMessage {
    PostMessage {
        items: vec![Item {
            id: message.id.clone(),
            text: message.text.clone(),
            urgency: message.urgency,
            guidance: false,
            place: message.place,
            from: message.from.clone(),
            accepted: message.accepted,
            passed_before,
        }],
        run: run.to_owned(),
    }
}

impl MessagesToRun for DefaultMessagesToRun {
    fn message_accepted(&self, e: &MessageAccepted, _: &PolicyContext) -> Said {
        if e.run.is_empty() {
            return Ok(Outputs::new());
        }
        Ok(Outputs::new().send_to(root(&e.run), post(&e.run, &e.message, false)))
    }

    fn messages_passed_on(&self, e: &MessagesPassedOn, _: &PolicyContext) -> Said {
        Ok(e.messages.iter().fold(Outputs::new(), |out, passed| {
            out.send_to(
                root(&e.run),
                post(&e.run, &passed.message, passed.passed_before),
            )
        }))
    }

    /// A run that is ending or over refuses: the worker is told, and keeps what it owes.
    fn refused(
        &self,
        command: MessagesToRunCommand,
        refusal: MessagesToRunRefusal,
        _: &Refused,
    ) -> Result<Option<RecordMessagesLeft>, Bug> {
        Ok(match (command, refusal) {
            (
                MessagesToRunCommand::PostMessage(c),
                MessagesToRunRefusal::RunIsOver(RunIsOver {}),
            ) => Some(RecordMessagesLeft { run: c.run }),
        })
    }

    fn stream_deleted(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _: &PolicyContext) -> Said {
        Ok(Outputs::new())
    }
}

#[cfg(test)]
#[path = "default_messages_to_run.test.rs"]
mod tests;
