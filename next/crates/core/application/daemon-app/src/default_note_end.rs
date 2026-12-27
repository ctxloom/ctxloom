//! DefaultNoteEnd: a run has ended; whoever waits for one is told. A reactor that does no outside work, only says so.

use seat::domain::RunEnded;

use crate::domain::*;
use crate::work::Work;

#[derive(Clone, Default)]
pub struct DefaultNoteEnd {
    pub work: Option<Work>,
}

fn nothing() -> Outputs<NoteEndSends> {
    Outputs::new()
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
        _: &ReactorContext,
    ) -> Result<Outputs<NoteEndSends>, Bug> {
        if let Some(work) = &self.work {
            work.note_end();
            // What was set aside for a run that is over is handled now, with nothing, and the stream of its seat goes on.
            crate::default_watch_runner::put_back(work, crate::work::seat_of(&event.run));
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
