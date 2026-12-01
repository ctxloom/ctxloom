//! The title policy: a live session with a prompt and no title is owed a
//! generated one, and a titler run's recorded answer is offered to its
//! session, once. Pure: the daemon hosts the titler and sends what
//! [`title_written`] answers.
//!
//! - [`title_prompt`] and [`launch_title`] say what the titler is asked and
//!   what its own session is titled (so it is never owed a title itself);
//! - [`title_written`] turns the answer into `SuggestTitle`, keyed
//!   `generated-title:<run>`, which the SESSION decides on (an earlier rename
//!   wins), and `RecordTitleWritten` on the run, keyed `title-written:<run>`.

use daemon_board::{TitleDue, TitleOwed};
use runs::{RecordTitleWritten, RUN_DOMAIN};
use sessions::{generated_title, RecordTitleFailed, SuggestTitle};

use crate::{session_cover, Keyed, KeyedFact};

pub use sessions::TITLER_AGENT;

/// What the titler is asked: a title for the session, from its first request.
pub fn title_prompt(owed: &TitleOwed) -> String {
    format!(
        "Write a title for a coding session from the opening request below. \
         Answer with the title alone: at most six words, no quotes, no trailing \
         punctuation.\n\n<request>\n{}\n</request>",
        owed.prompt
    )
}

/// The title the titler's own session is launched with, so no title is
/// generated for it.
pub fn launch_title(owed: &TitleOwed) -> String {
    format!("title: {}", owed.harp)
}

/// What a titler run's recorded answer comes to: the suggestion for its
/// session (none when the answer yields no usable title) and the record on
/// the run that it was dealt with. `None` when the run or the session is
/// named by no UUID.
pub fn title_written(
    due: &TitleDue,
) -> Option<(Option<Keyed<SuggestTitle>>, KeyedFact<RecordTitleWritten>)> {
    let run = uuid::Uuid::parse_str(&due.run).ok()?;
    let usable = generated_title(&due.answer).is_some();
    let suggest = usable
        .then(|| {
            Some(Keyed {
                project_id: due.project_id.clone(),
                cover: session_cover(&due.session)?,
                key: format!("generated-title:{}", due.run),
                command: SuggestTitle {
                    title: due.answer.clone(),
                    run: due.run.clone(),
                },
            })
        })
        .flatten();
    if usable && suggest.is_none() {
        return None;
    }
    let written = KeyedFact {
        project_id: due.project_id.clone(),
        cover: angzarr_embedded::v1::Cover {
            domain: RUN_DOMAIN.to_string(),
            root: Some(angzarr_embedded::v1::Uuid::from_bytes(*run.as_bytes())),
            edition: None,
        },
        external_id: format!("title-written:{}", due.run),
        fact: RecordTitleWritten { applied: usable },
    };
    Some((suggest, written))
}

/// What a titler that could not be hosted, or ended without an answer,
/// records on the session it was for, keyed `title-failed:<session>:<retitle>`
/// so a resend is a duplicate. `None` when the session is named by no UUID.
pub fn title_failed(
    purpose: &runs::TitlePurpose,
    reason: &str,
) -> Option<KeyedFact<RecordTitleFailed>> {
    Some(KeyedFact {
        project_id: purpose.project_id.clone(),
        cover: session_cover(&purpose.session)?,
        external_id: format!("title-failed:{}:{}", purpose.session, purpose.retitle),
        fact: RecordTitleFailed {
            retitle: purpose.retitle.clone(),
            reason: reason.to_string(),
        },
    })
}

#[cfg(test)]
#[path = "title.test.rs"]
mod tests;
