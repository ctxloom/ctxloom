//! DefaultNoteEnd: a run has ended; whoever waits for one is told. A reactor that does no outside work but to say so: to the one
//! who waits, and to an orchestrator whose message may have been lost with the run (once: the notice has an id of its own).

use seat::domain::{AskEnded, Caller, MessageMaybeLost, Origin, RunEnded, SendToSeat};
use seat::words::{Text, Way};

use crate::core::times_of;
use crate::domain::*;
use crate::facts::SeatFacts;
use crate::shop::{cover_of, events, root};
use crate::work::{seat_of, Work};

#[derive(Clone, Default)]
pub struct DefaultNoteEnd {
    pub work: Option<Work>,
}

fn nothing() -> Outputs<NoteEndSends> {
    Outputs::new()
}

/// What a message that an agent sent to a seat of a person, and that its run lost, is told to its sender: that it may have been lost,
/// by whom, and what it said, so that it does not go on as if the message had been read. The person's own messages are the person's
/// to know of, in the inbox. The notice has an id of its own, so that it is given once.
async fn orchestrators_to_tell(
    work: &Work,
    ctx: &ReactorContext,
    run: &str,
    maybe_lost: &[String],
) -> Result<Outputs<NoteEndSends>, Bug> {
    let shop = work.handle.need()?;
    let facts = SeatFacts::of(&events(&shop, &cover_of(ctx.source_root())).await?);
    let lost_by = seat_of(run);
    let times = work
        .outside
        .config
        .times()
        .ok()
        .as_ref()
        .map_or_else(Default::default, times_of);
    let mut out = Outputs::new();
    for id in maybe_lost {
        let Some(text) = facts.texts.iter().find(|t| &t.id == id) else {
            continue;
        };
        // Written by a seat that is not the person ("you") nor ctxloom itself: an agent, who can be told.
        let by = text.from.as_str();
        if by.is_empty() || by == "you" || by == "ctxloom" || by == lost_by {
            continue;
        }
        let notice = Text {
            id: format!("{run}/lost/{id}"),
            text: format!(
                "ctxloom: {lost_by} may have lost your message \"{}\": it was given to it, and no turn had answered it when its run ended",
                text.text
            ),
            way: Way::Wake,
            from: "ctxloom".to_owned(),
            retry: false,
        };
        out = out.send_to(
            root(by),
            SendToSeat {
                text: notice,
                caller: Caller {
                    origin: Origin::Agent,
                    seat: String::new(),
                },
                times: times.clone(),
            },
        );
    }
    Ok(out)
}

impl NoteEnd for DefaultNoteEnd {
    async fn run_ended_verdict(
        &self,
        _: &RunEnded,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<NoteEndSends>>, Bug> {
        Ok(Verdict::Deliver)
    }

    async fn run_ended(
        &self,
        event: &RunEnded,
        ctx: &ReactorContext,
    ) -> Result<Outputs<NoteEndSends>, Bug> {
        if let Some(work) = &self.work {
            work.note_end();
            work.texts
                .forget_run(crate::work::seat_of(&event.run), &event.run);
            // What was set aside for a run that is over is handled now, with nothing, and the stream of its seat goes on.
            crate::default_watch_runner::put_back(work, crate::work::seat_of(&event.run));
            if !event.maybe_lost.is_empty() {
                return orchestrators_to_tell(work, ctx, &event.run, &event.maybe_lost).await;
            }
        }
        Ok(nothing())
    }

    async fn message_maybe_lost_verdict(
        &self,
        _: &MessageMaybeLost,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<NoteEndSends>>, Bug> {
        Ok(Verdict::Deliver)
    }

    /// A hand-over of an ended run, told late: its sender, if an agent, is told as for any message that its run lost.
    async fn message_maybe_lost(
        &self,
        event: &MessageMaybeLost,
        ctx: &ReactorContext,
    ) -> Result<Outputs<NoteEndSends>, Bug> {
        match &self.work {
            Some(work) => {
                orchestrators_to_tell(work, ctx, &event.run, std::slice::from_ref(&event.message))
                    .await
            }
            None => Ok(nothing()),
        }
    }

    /// What the seat refuses of the notice (it is closed, or unknown) is of no consequence to the end of a run.
    async fn refused_verdict(
        &self,
        _: NoteEndCommand,
        _: NoteEndRefusal,
        _: &ReactorContext,
    ) -> Result<Verdict<Option<seat::domain::RecordRunnerGone>>, Bug> {
        Ok(Verdict::Deliver)
    }

    async fn refused(
        &self,
        _: NoteEndCommand,
        _: NoteEndRefusal,
        _: &ReactorContext,
    ) -> Result<Option<seat::domain::RecordRunnerGone>, Bug> {
        Ok(None)
    }

    /// An ask ended: a person's answer that waits to hear how it came out is told.
    async fn ask_ended_verdict(
        &self,
        _: &AskEnded,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<NoteEndSends>>, Bug> {
        Ok(Verdict::Deliver)
    }

    async fn ask_ended(
        &self,
        _: &AskEnded,
        _: &ReactorContext,
    ) -> Result<Outputs<NoteEndSends>, Bug> {
        if let Some(work) = &self.work {
            work.note_end();
        }
        Ok(nothing())
    }

    async fn stream_deleted_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<NoteEndSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }

    async fn stream_ended_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<NoteEndSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }
}
