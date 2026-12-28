//! DefaultPostToRun: a message that the worker accepted for a run that lives is posted to that run, which is in another process.
//! Before each try (a second included) the verdict reads the worker's record: a run whose end is recorded, or a worker that is closed,
//! is answered with nothing, so that the event is handled and the stream goes on. What the run refuses (it is over) is answered
//! with nothing too: the message waits in the worker, and the next run is given it.

use run::domain::{PostMessage, RunRoot};
use worker::domain::MessageAccepted;

use crate::domain::*;
use crate::facts::WorkerFacts;
use crate::shop::{cover_of, events};
use crate::work::{run_uuid, Work};

#[derive(Clone, Default)]
pub struct DefaultPostToRun {
    pub work: Option<Work>,
}

/// The text in the run's words: the same words, spoken by the other crate's types.
pub fn run_text(text: &words::domain::Text) -> words::domain::Text {
    words::domain::Text {
        id: text.id.clone(),
        text: text.text.clone(),
        way: words::domain::Way::try_from(i32::from(text.way)).unwrap_or(words::domain::Way::Wake),
        from: text.from.clone(),
        retry: text.retry,
    }
}

/// The text on the wire, as the words crate spells it.
pub fn wire_text(text: &words::domain::Text) -> words::wire::Text {
    words::wire::Text::from(text.clone())
}

fn nothing() -> Outputs<PostToRunSends> {
    Outputs::new()
}

/// Whether the run is over as the worker's record says: its end is recorded, or the worker is closed.
pub async fn over(work: &Work, ctx: &ReactorContext, run: &str) -> Result<bool, Bug> {
    let shop = work.handle.need()?;
    let facts = WorkerFacts::of(&events(&shop, &cover_of(ctx.source_root())).await?);
    Ok(facts.ended.contains(run) || facts.closed)
}

/// Whether a message can be posted to the run: it is not over, and its runner speaks a version that this daemon can talk to. What
/// cannot be posted waits in the worker, and the run that follows the end of this one is given it. A stop is no message: it is told
/// to the run all the same, as it is to a runner that no longer reacts.
async fn can_post(work: &Work, ctx: &ReactorContext, run: &str) -> Result<bool, Bug> {
    let shop = work.handle.need()?;
    let facts = WorkerFacts::of(&events(&shop, &cover_of(ctx.source_root())).await?);
    Ok(!(facts.ended.contains(run) || facts.closed || facts.cannot_talk_to(run)))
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
        Ok(match can_post(work, ctx, &event.run).await? {
            false => Verdict::Skip(nothing()),
            true => Verdict::Deliver,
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
