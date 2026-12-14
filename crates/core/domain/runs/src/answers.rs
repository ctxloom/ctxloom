//! What a titler's or a distill's turn answered, addressed to what the answer is
//! for: a run whose purpose is a title's emits `TitleAnswered` for the session
//! to title, and one whose purpose is a distill's `DistillAnswered` for the file
//! to replace, in the decision that records the turn's answer. Policies turn
//! them into the target's own command (`ctxloom-policies`); the run decides
//! nothing about the target.
//!
//! Only a run's first answer is addressed: a later turn of the same run (a run
//! starts a fresh conversation and asks once) is none of its purpose's. A
//! distill's answer under a fiftieth of its source is taken for a truncated one
//! ([`FLOOR_PERCENT`]) and addressed to no file: the good distillation survives.

use sha2::{Digest, Sha256};

use crate::asks::Emitted;
use crate::{DistillAnswered, RunState, TitleAnswered};

/// The floor a distilled answer must clear, in hundredths of its source's
/// length. The library's own check of the same answer (`library`'s `distill`
/// read model) uses the same floor; a domain depends on no read model, so it
/// is said here too.
pub const FLOOR_PERCENT: u64 = 2;

/// Whether `answer` is implausibly short for a source of `source_chars`
/// characters: both counted in characters, the answer trimmed.
fn implausibly_short(source_chars: u64, answer: &str) -> bool {
    let got = answer.trim().chars().count() as u64;
    got * 100 < source_chars * FLOOR_PERCENT
}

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
        if !implausibly_short(distill.source_chars, answer) {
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
    }
    events
}

#[cfg(test)]
#[path = "answers.test.rs"]
mod tests;
