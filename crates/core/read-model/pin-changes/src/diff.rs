//! A unified diff of two texts (context 3), rendered by `similar`.

use std::time::Duration;

use similar::{Algorithm, TextDiff};

/// How long the line comparison may run. The texts are untrusted (script files
/// of a remote tree); past this `similar` stops looking for common lines and
/// shows what is left as removed and added, so the work does not depend on how
/// different the texts are.
const DEADLINE: Duration = Duration::from_secs(2);

/// Lines of unchanged text around each change.
const CONTEXT: usize = 3;

/// The unified diff from `before` to `after` of the file `path`: `--- a/<path>`
/// and `+++ b/<path>`, then hunks of three lines of context, each prefixed
/// ` `, `-` or `+`. Empty when the two are the same.
pub fn unified_diff(path: &str, before: &str, after: &str) -> String {
    let (before, after) = (terminated(before), terminated(after));
    TextDiff::configure()
        .algorithm(Algorithm::Myers)
        .timeout(DEADLINE)
        .diff_lines(&before, &after)
        .unified_diff()
        .context_radius(CONTEXT)
        .header(&format!("a/{path}"), &format!("b/{path}"))
        .to_string()
}

/// `text` with a final line break when it has lines: a missing one is not a
/// change of lines.
fn terminated(text: &str) -> String {
    if text.is_empty() || text.ends_with('\n') {
        text.to_string()
    } else {
        format!("{text}\n")
    }
}

#[cfg(test)]
#[path = "diff.test.rs"]
mod tests;
