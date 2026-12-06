//! The catalog's resource names (OD-40, B1; design §1.2 and §3.2 to §3.6):
//! a bundle's name from its catalog name, with its origin in the pattern
//! (OQ-4), an item's below its bundle's, a configured reference resolved to
//! a name where its text says which (a reference it cannot place keeps its
//! text, OQ-16), and the write path every catalog write answers through.
//!
//! An ID on disk that breaks the item grammar (OQ-6) is named as it is: the
//! grammar is enforced where a write mints a name, and a name already on
//! disk still reads.

use std::io::{self, Write};

use cli_support::Exit;
use ctxloom_presentation::as_v2;
use daemon_proto::v1;
use daemon_proto::{Lifts, SchemaName};
use library_application::{Notice, Outcome};
use serde::Serialize;

use crate::{failed, output_failure, Context, Failure};

pub(crate) use library_api::names::{profile_ref, reference_name};

/// A distilled form there or not.
pub(crate) fn distilled(there: bool) -> i32 {
    if there {
        v1::DistilledState::Fresh as i32
    } else {
        v1::DistilledState::None as i32
    }
}

#[cfg(test)]
pub(crate) use library_api::resources::shown_distilled;

/// A catalog answer: the notices, said; then its error, or its json (the
/// view as its API message, named under the parent the names give, asked
/// only here), or its text with the notes it adds. `explicit_json` keeps a
/// verb that answered in text only answering in text unless json is asked
/// for by name. The exit is `exit`'s.
#[allow(clippy::too_many_arguments)]
pub(crate) fn answer<T, V>(
    cx: &Context<'_>,
    outcome: Outcome<T>,
    out: &mut dyn Write,
    err: &mut dyn Write,
    explicit_json: bool,
    message: impl FnOnce(&str, &T) -> V::V1,
    text: impl FnOnce(&T, &mut dyn Write, &mut Vec<Notice>) -> io::Result<()>,
    exit: impl FnOnce(&T) -> Exit,
) -> Result<Exit, Failure>
where
    V: Lifts + SchemaName + Serialize,
    V::V1: Clone,
{
    let speaker = cx.answering(explicit_json);
    speaker.notices(&Notice::collapse_stale(outcome.notices), err);
    let value = outcome.result.map_err(failed)?;
    let json = speaker.format().structured();
    let mut notes = Vec::new();
    if json {
        let parent = cx.names.parent()?;
        speaker
            .answer(
                out,
                &as_v2::<V>(&message(&parent, &value)).map_err(crate::lift_failure)?,
                |_| Ok(()),
            )
            .map_err(output_failure)?;
    } else {
        text(&value, out, &mut notes).map_err(output_failure)?;
    }
    let said: Vec<Notice> = notes;
    speaker.notices(&said, err);
    Ok(exit(&value))
}

/// A read or a write that answers ok.
pub(crate) fn ok<T>(_: &T) -> Exit {
    Exit::OK
}

#[cfg(test)]
#[path = "catalog.test.rs"]
mod tests;
