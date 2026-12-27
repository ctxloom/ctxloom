//! DefaultPostToRun: a message that the seat accepted for a run that lives is posted to that run, which is in another process.
//! Before each try (a second included) the verdict reads the seat's record: a run whose end is recorded, or a seat that is closed,
//! is answered with nothing, so that the event is handled and the stream goes on. What the run refuses (it is over) is answered
//! with nothing too: the message waits in the seat, and the next run is given it.

use run::domain::{PostMessage, RunRoot};
use seat::domain::MessageAccepted;

use crate::domain::*;
use crate::facts::SeatFacts;
use crate::shop::{cover_of, events};
use crate::work::{run_uuid, Work};

#[derive(Clone, Default)]
pub struct DefaultPostToRun {
    pub work: Option<Work>,
}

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

fn nothing() -> Outputs<PostToRunSends> {
    Outputs::new()
}

/// Whether the run is over as the seat's record says: its end is recorded, or the seat is closed.
pub async fn over(work: &Work, ctx: &ReactorContext, run: &str) -> Result<bool, Bug> {
    let shop = work.handle.need()?;
    let facts = SeatFacts::of(&events(&shop, &cover_of(ctx.source_root())).await?);
    Ok(facts.ended.contains(run) || facts.closed)
}

impl PostToRun for DefaultPostToRun {
    async fn message_accepted_verdict(
        &self,
        event: &MessageAccepted,
        ctx: &ReactorContext,
    ) -> Result<Verdict<Outputs<PostToRunSends>>, Bug> {
        // A message accepted for no run waits for the one that is wished.
        if event.run.is_empty() {
            return Ok(Verdict::Skip(nothing()));
        }
        let work = self
            .work
            .as_ref()
            .ok_or_else(|| Bug::new("daemon-app-without-work"))?;
        Ok(match over(work, ctx, &event.run).await? {
            true => Verdict::Skip(nothing()),
            false => Verdict::Deliver,
        })
    }

    async fn message_accepted(
        &self,
        event: &MessageAccepted,
        _: &ReactorContext,
    ) -> Result<Outputs<PostToRunSends>, Bug> {
        Ok(Outputs::new().send_to(
            RunRoot::of(run_uuid(&event.run)),
            PostMessage {
                text: run_text(&event.text),
            },
        ))
    }

    async fn refused_verdict(
        &self,
        _: PostToRunCommand,
        _: PostToRunRefusal,
        _: &ReactorContext,
    ) -> Result<Verdict<()>, Bug> {
        Ok(Verdict::Deliver)
    }

    async fn refused(
        &self,
        _: PostToRunCommand,
        _: PostToRunRefusal,
        _: &ReactorContext,
    ) -> Result<(), Bug> {
        Ok(())
    }

    async fn stream_deleted_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<PostToRunSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }

    async fn stream_ended_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<PostToRunSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }
}
