//! A unified diff of two texts, line by line (what Go's `difflib` prints for
//! `materialize --diff`): a `---`/`+++` header, then hunks with three lines of
//! context, rendered by `similar`. The lines are compared by value; the edit
//! script is Myers', so a line moved shows as removed and added.

use std::time::Duration;

use similar::{Algorithm, TextDiff};

/// Lines of unchanged text around each change.
const CONTEXT: usize = 3;

/// How long the line comparison may run; past it `similar` shows what is left
/// as removed and added, so the work stays bounded on any text.
const DEADLINE: Duration = Duration::from_secs(2);

/// The unified diff turning `from_text` into `to_text`, named `from_name` and
/// `to_name` in its header; empty when the two are the same text.
pub(crate) fn unified(from_text: &str, to_text: &str, from_name: &str, to_name: &str) -> String {
    let (from, to) = (by_lines(from_text), by_lines(to_text));
    TextDiff::configure()
        .algorithm(Algorithm::Myers)
        .timeout(DEADLINE)
        .diff_lines(&from, &to)
        .unified_diff()
        .context_radius(CONTEXT)
        .header(from_name, to_name)
        .to_string()
}

/// `text` as lines each ended by `\n`: a missing final line break, or a `\r\n`
/// against a `\n`, is not a change of lines.
fn by_lines(text: &str) -> String {
    text.lines().map(|line| format!("{line}\n")).collect()
}

#[cfg(test)]
#[path = "diff.test.rs"]
mod tests;
