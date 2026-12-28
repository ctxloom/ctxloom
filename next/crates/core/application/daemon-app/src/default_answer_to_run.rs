//! DefaultAnswerToRun: the person's answer, recorded by the worker, is passed on to the run that holds the ask. It is sent from the
//! record, as messages and stops are, so that what cannot be sent (the runner is away) is set aside and put back when the runner is
//! there, and a daemon that died after the record and before the sending sends it when it is back. A repeat changes nothing: the run
//! ends an ask once.
//!
//! The verdict reads the worker's record before each try: a run that ended, an ask that ended, or a worker that is closed needs nothing,
//! and is handled with nothing so that the stream goes on.

use run::domain::{AnswerPermission, RunRoot};
use worker::domain::AskAnswered;

use crate::domain::*;
use crate::facts::WorkerFacts;
use crate::shop::{cover_of, events};
use crate::work::{run_uuid, Work};

#[derive(Clone, Default)]
pub struct DefaultAnswerToRun {
    pub work: Option<Work>,
}

fn nothing() -> Outputs<AnswerToRunSends> {
    Outputs::new()
}

impl AnswerToRun for DefaultAnswerToRun {
    async fn ask_answered_verdict(
        &self,
        event: &AskAnswered,
        ctx: &ReactorContext,
    ) -> Result<Verdict<Outputs<AnswerToRunSends>>, Bug> {
        let work = self
            .work
            .as_ref()
            .ok_or_else(|| Bug::new("daemon-app-without-work"))?;
        let shop = work.handle.need()?;
        let facts = WorkerFacts::of(&events(&shop, &cover_of(ctx.source_root())).await?);
        let needed = !facts.ask_ends.contains_key(&event.call)
            && !facts.ended.contains(&event.run)
            && !facts.closed;
        Ok(if needed {
            Verdict::Deliver
        } else {
            Verdict::Skip(nothing())
        })
    }

    async fn ask_answered(
        &self,
        event: &AskAnswered,
        _: &ReactorContext,
    ) -> Result<Outputs<AnswerToRunSends>, Bug> {
        Ok(Outputs::new().send_to(
            RunRoot::of(run_uuid(&event.run)),
            AnswerPermission {
                call: event.call.clone(),
                option: event.option.clone(),
            },
        ))
    }

    /// The run refused the answer: the ask ended before it came, and the run tells the worker how. Nothing is answered for it here.
    async fn refused_verdict(
        &self,
        _: AnswerToRunCommand,
        _: AnswerToRunRefusal,
        _: &ReactorContext,
    ) -> Result<Verdict<()>, Bug> {
        Ok(Verdict::Deliver)
    }

    async fn refused(
        &self,
        _: AnswerToRunCommand,
        _: AnswerToRunRefusal,
        _: &ReactorContext,
    ) -> Result<(), Bug> {
        Ok(())
    }

    async fn stream_deleted_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<AnswerToRunSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }

    async fn stream_ended_verdict(
        &self,
        _: &ReactorContext,
    ) -> Result<Verdict<Outputs<AnswerToRunSends>>, Bug> {
        Ok(Verdict::Skip(nothing()))
    }
}
