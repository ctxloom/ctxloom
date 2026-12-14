//! The title-answer policy: a titler run's answer, addressed to the session it
//! titles (`TitleAnswered`), is offered there as a suggested title.
//!
//! Its command is keyed by the kernel from this policy's `NAME` and the event it
//! answers, so a redelivery of the event offers nothing more. Whether the
//! session takes the offer is its own decision: an earlier rename wins, and a
//! standing retitle request lets it replace a title already held. An answer that
//! yields no usable title offers nothing.

use angzarr_embedded::markup::{Outputs, Refused};
use angzarr_embedded::v1::Uuid;
use runs::TitleAnswered;
use sessions::{generated_title, parse_id, SessionRoot, SuggestTitle};

use crate::bugs::REFUSAL_UNANSWERED;
use crate::domain::{
    AggregateRoot, Bug, PolicyContext, TitleAnswerPolicy, TitleAnswerPolicyCommand,
    TitleAnswerPolicyRefusal, TitleAnswerPolicyRefusalSends, TitleAnswerPolicySends,
};

/// `TitleAnswered` on a titler's run → `SuggestTitle` on the session it titles.
#[derive(Clone, Debug, Default)]
pub struct TitleAnswer;

impl TitleAnswerPolicy for TitleAnswer {
    fn title_answered(
        &self,
        answered: &TitleAnswered,
        ctx: &PolicyContext,
    ) -> Result<Outputs<TitleAnswerPolicySends>, Bug> {
        let run = ctx.source_root().to_string();
        Ok(match suggestion(&run, answered) {
            Some((to, suggest)) => Outputs::new().send_to(SessionRoot::of(to), suggest),
            None => Outputs::new(),
        })
    }

    fn refused(
        &self,
        _command: TitleAnswerPolicyCommand,
        refusal: TitleAnswerPolicyRefusal,
        _ctx: &Refused,
    ) -> Result<Outputs<TitleAnswerPolicyRefusalSends>, Bug> {
        let TitleAnswerPolicyRefusal::NoSession(_) = refusal;
        Err(Bug::new(REFUSAL_UNANSWERED)
            .arg("command", "SuggestTitle")
            .arg("refusal", "NoSession"))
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

#[cfg(test)]
#[path = "title_answer.test.rs"]
mod tests;
