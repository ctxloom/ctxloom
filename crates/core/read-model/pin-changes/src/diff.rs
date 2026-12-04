//! A unified diff of two texts (Go's `difflib.GetUnifiedDiffString`, context
//! 3), by the `similar` crate.

use similar::TextDiff;

/// The unified diff from `before` to `after` of the file `path`: `--- a/<path>`
/// and `+++ b/<path>`, then hunks of three lines of context, each prefixed
/// ` `, `-` or `+`. Empty when the two are the same.
pub fn unified_diff(path: &str, before: &str, after: &str) -> String {
    let (a, b) = (lines(before), lines(after));
    TextDiff::from_slices(&a, &b)
        .unified_diff()
        .context_radius(3)
        .missing_newline_hint(false)
        .header(&format!("a/{path}"), &format!("b/{path}"))
        .to_string()
}

/// `text` as lines, without the final line break.
fn lines(text: &str) -> Vec<&str> {
    let mut all: Vec<&str> = text.split('\n').collect();
    if all.last() == Some(&"") {
        all.pop();
    }
    all
}

#[cfg(test)]
#[path = "diff.test.rs"]
mod tests;
