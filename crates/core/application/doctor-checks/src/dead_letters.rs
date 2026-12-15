//! `dead-letters`: the letters the kernel dead-lettered (a projector's or a
//! policy's step it could not take and had no caller to answer), kept in the
//! store and surveyed by the daemon, which alone opens it.
//!
//! - `ok`: none is kept;
//! - `warn`: one or more is, each named by its component, its session's harp
//!   (else its stream) and the reason it was given up on, or the survey
//!   could not be read.
//!
//! Doctor removes no letter.

use crate::checks::{Check, Status};

/// The row's check name.
pub const CHECK: &str = "dead-letters";

/// The row's name.
const NAME: &str = "dead letters";

/// How many letters the line names before it counts the rest.
pub const SHOWN: usize = 5;

/// What to do about a letter: it is a defect of the component named.
const REMEDY: &str = "a dead letter is a defect of the named component (the event it could not \
                      take is passed, never retried); report it with the reason shown; doctor \
                      removes none";

/// One dead letter, as doctor says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeadLetterFinding {
    /// The component that could not take its input.
    pub component: String,
    /// The stream the letter is about.
    pub stream: String,
    /// That stream's session harp, when it is a session's.
    pub session: Option<String>,
    /// The reason key (or refusal type) it was given up on.
    pub why: String,
}

/// The row for `letters`, or why the survey could not be read.
pub fn dead_letters(letters: &Result<Vec<DeadLetterFinding>, String>) -> Check {
    let (status, detail, remedy) = match letters {
        Err(error) => (
            Status::Warn,
            format!("the dead letters cannot be read: {error}"),
            REMEDY,
        ),
        Ok(letters) if letters.is_empty() => (Status::Ok, "no dead letter is kept".to_string(), ""),
        Ok(letters) => (Status::Warn, described(letters), REMEDY),
    };
    Check {
        check: CHECK.to_string(),
        name: NAME.to_string(),
        status,
        detail,
        remedy: remedy.to_string(),
    }
}

fn described(letters: &[DeadLetterFinding]) -> String {
    let mut lines: Vec<String> = letters
        .iter()
        .take(SHOWN)
        .map(|letter| {
            format!(
                "{} on {} ({})",
                letter.component,
                letter.session.as_deref().unwrap_or(&letter.stream),
                letter.why
            )
        })
        .collect();
    if letters.len() > SHOWN {
        lines.push(format!("and {} more", letters.len() - SHOWN));
    }
    format!("{} dead letter(s): {}", letters.len(), lines.join("; "))
}
