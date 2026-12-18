//! What a titler's or a distill's turn answered, addressed to what the answer is
//! for: a run whose purpose is a title's emits `TitleAnswered` for the session
//! to title, and one whose purpose is a distill's `DistillAnswered` for the file
//! to replace, in the decision that records the turn's answer. Policies turn
//! them into the target's own command (`ctxloom-policies`); the run decides
//! nothing about the target.
//!
//! Only a run's first answer is addressed: a later turn of the same run (a run
//! starts a fresh conversation and asks once) is none of its purpose's. A
//! distill's answer is addressed to its file whatever its length.

use sha2::{Digest, Sha256};

use crate::asks::Emitted;
use crate::{DistillAnswered, RunState, TitleAnswered};

/// The events that address the answer of the turn that just completed, to be
/// recorded after it: none unless the run is a titler's or a distill's and this
/// is its first answer.
pub(crate) fn addressed<E: Emitted + From<TitleAnswered> + From<DistillAnswered>>(
    mut events: E,
    state: &RunState,
    answer: &str,
) -> E {
    if state.answer.is_some() {
        return events;
    }
    if let Some(title) = &state.title {
        events = events.then_record(TitleAnswered {
            target: title.session.clone(),
            project_id: title.project_id.clone(),
            retitle: title.retitle.clone(),
            attempt: title.attempt,
            answer: answer.to_string(),
        });
    }
    if let Some(distill) = &state.distill {
        let trimmed = answer.trim();
        events = events.then_record(DistillAnswered {
            reference: distill.reference.clone(),
            kind: distill.kind.clone(),
            digest: distill.digest.clone(),
            tree: distill.tree.clone(),
            path: distill.path.clone(),
            base_oid: distill.base_oid.clone(),
            etag: distill.etag.clone(),
            answer: trimmed.to_string(),
            content_oid: hex::encode(Sha256::digest(trimmed.as_bytes())),
            cwd: distill.cwd.clone(),
            session: state.session.clone(),
        });
    }
    events
}

#[cfg(test)]
#[path = "answers.test.rs"]
mod tests;
