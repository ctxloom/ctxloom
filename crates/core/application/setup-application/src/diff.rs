//! A unified diff of two texts, line by line (what Go's `difflib` prints for
//! `materialize --diff`): a `---`/`+++` header, then hunks with three lines of
//! context. The lines are compared by value; the edit script is a longest
//! common subsequence, so a line moved shows as removed and added. The edit
//! script and the hunks are the `similar` crate's.

use similar::TextDiff;

/// The unified diff turning `from_text` into `to_text`, named `from_name` and
/// `to_name` in its header; empty when the two are the same text.
pub(crate) fn unified(from_text: &str, to_text: &str, from_name: &str, to_name: &str) -> String {
    let from: Vec<&str> = from_text.lines().collect();
    let to: Vec<&str> = to_text.lines().collect();
    TextDiff::from_slices(&from, &to)
        .unified_diff()
        .context_radius(3)
        .missing_newline_hint(false)
        .header(from_name, to_name)
        .to_string()
}

#[cfg(test)]
#[path = "diff.test.rs"]
mod tests;
