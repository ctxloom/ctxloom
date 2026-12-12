//! The title-answer policy: a titler run's answer, addressed to the session it
//! titles (`TitleAnswered`), is offered there as a suggested title.
//!
//! Its command is keyed by the kernel from this policy's `NAME` and the event it
//! answers, so a redelivery of the event offers nothing more. Whether the
//! session takes the offer is its own decision: an earlier rename wins, and a
//! standing retitle request lets it replace a title already held. An answer that
//! yields no usable title offers nothing.

use angzarr_embedded::coded_diagnostic::Report;
use angzarr_embedded::markup::{Commands, Policy, PolicyContext};
use angzarr_embedded::v1::Uuid;
use angzarr_embedded::{Any, Payload as _, Registry};
use runs::{RunAggregate, RunEvent, TitleAnswered};
use sessions::{generated_title, parse_id, SessionAggregate, SuggestTitle};

/// `TitleAnswered` on a titler's run → `SuggestTitle` on the session it titles.
pub(crate) struct TitleAnswer;

impl Policy for TitleAnswer {
    const NAME: &'static str = "ctxloom-policies::title_answer";
    type Source = RunAggregate;
    type Target = SessionAggregate;

    fn on_event(
        &self,
        event: &Any,
        ctx: &PolicyContext,
    ) -> Result<Option<Commands<SessionAggregate>>, Report> {
        let RunEvent::TitleAnswered(answered) =
            RunEvent::from_any(event).map_err(|e| Report::of(&e))?
        else {
            return Ok(None);
        };
        let run = ctx.source_root().to_string();
        Ok(suggestion(&run, &answered).map(|(to, suggest)| Commands::none().to(to, suggest)))
    }
}

/// The session's stream and the suggestion `answered` owes it, from the titler
/// run `run`: none when the answer yields no usable title, or the target names
/// no session stream.
fn suggestion(run: &str, answered: &TitleAnswered) -> Option<(Uuid, SuggestTitle)> {
    generated_title(&answered.answer)?;
    let to = Uuid::from_bytes(*parse_id(&answered.target).ok()?.as_bytes());
    Some((
        to,
        SuggestTitle {
            title: answered.answer.clone(),
            run: run.to_string(),
        },
    ))
}

/// Registers this module's policies on `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry
        .policy(TitleAnswer)
        .expect("the title-answer policy registers once");
}

#[cfg(test)]
#[path = "title_answer.test.rs"]
mod tests;
