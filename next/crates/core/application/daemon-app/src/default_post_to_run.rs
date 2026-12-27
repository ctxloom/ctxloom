//! DefaultPostToRun: a message that the seat accepted for a run that lives is posted to that run, which is in another process.
//! A refusal (the run is over) is answered with nothing: the message waits in the seat, and the next run is given it.

use run::domain::{PostMessage, RunRoot};

use crate::domain::*;
use crate::work::run_uuid;

#[derive(Clone, Debug, Default)]
pub struct DefaultPostToRun;

/// The text in the run's words: the same words, spoken by the other crate's types.
pub fn run_text(text: &seat::words::Text) -> run::words::Text {
    run::words::Text {
        id: text.id.clone(),
        text: text.text.clone(),
        way: run::words::Way::try_from(i32::from(text.way)).unwrap_or(run::words::Way::Wake),
        from: text.from.clone(),
        retry: text.retry,
    }
}

/// The text on the wire, as the words crate spells it.
pub fn wire_text(text: &seat::words::Text) -> words::wire::Text {
    words::wire::Text::from(text.clone())
}

impl PostToRun for DefaultPostToRun {
    fn message_accepted(
        &self,
        event: &::seat::domain::MessageAccepted,
        _: &PolicyContext,
    ) -> Result<Outputs<PostToRunSends>, Bug> {
        // A message accepted for no run waits for the one that is wished.
        if event.run.is_empty() {
            return Ok(Outputs::new());
        }
        Ok(Outputs::new().send_to(
            RunRoot::of(run_uuid(&event.run)),
            PostMessage {
                text: run_text(&event.text),
            },
        ))
    }

    fn refused(&self, _: PostToRunCommand, _: PostToRunRefusal, _: &Refused) -> Result<(), Bug> {
        Ok(())
    }

    fn stream_deleted(&self, _: &PolicyContext) -> Result<Outputs<PostToRunSends>, Bug> {
        Ok(Outputs::new())
    }

    fn stream_ended(&self, _: &PolicyContext) -> Result<Outputs<PostToRunSends>, Bug> {
        Ok(Outputs::new())
    }
}
