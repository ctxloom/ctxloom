//! The daemon's log: one envelope per line (`daemon.log` is a stream). The
//! one writer of that file's lines: the daemon's own words, the
//! supervisor's, and the notes and failure of the daemon's verbs are each
//! written here and nowhere else, so no line of it is prose or a bare
//! diagnostic.
//!
//! A line of words is an answer of type `ctxloom.cli.v1.DaemonLog`, its
//! value `{at, message}` (`at` the seconds since the Unix epoch); a note a
//! verb said is the same answer with the diagnostic in its `notes`; a failure
//! is the envelope that carries it as its `error`, with no value.

use std::io::{self, Write};

use presentation::line::Line;
use presentation::{Envelope, NoValue};
use serde::Serialize;

use crate::{Document, PROG};

crate::schema!(
    /// A line of the daemon's log: what happened, and when.
    DaemonLogSchema = "ctxloom.cli.v1.DaemonLog"
);

#[derive(Serialize)]
struct Said<'a> {
    at: u64,
    message: &'a str,
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// `document` as one line, written in one `write_all`: the daemon and its
/// supervisor append to one file, and a line is never split between them.
fn line_of(out: &mut dyn Write, document: &impl Serialize) -> io::Result<()> {
    let mut line = Vec::new();
    presentation::write_json_line(&mut line, document)?;
    out.write_all(&line)?;
    out.flush()
}

fn answer(out: &mut dyn Write, message: &str, notes: &[Line]) -> io::Result<()> {
    let said = Said { at: now(), message };
    let value = Document::<DaemonLogSchema, _>::of(&said);
    line_of(out, &Envelope::answer(PROG, &value, notes))
}

/// One line of words in the log.
pub fn write_log_line(out: &mut dyn Write, message: &str) -> io::Result<()> {
    answer(out, message, &[])
}

/// One note a verb said, as a line of the log: its message, the diagnostic
/// itself in `notes`.
pub(crate) fn write_note(out: &mut dyn Write, note: &Line) -> io::Result<()> {
    answer(out, &note.message, std::slice::from_ref(note))
}

/// A verb's failure, as the line of the log that carries it as its `error`.
pub(crate) fn write_failure(out: &mut dyn Write, error: &Line) -> io::Result<()> {
    line_of(out, &Envelope::<NoValue>::failure(PROG, &[], error))
}
