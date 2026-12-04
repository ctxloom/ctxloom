//! What an engine adapter says of a tool call, readably, through the engine
//! extension (`<engine>.summary`, `<engine>.result`, `<engine>.exit`): ONE
//! meaningful line of the call's input, the first lines of its result, and a
//! shell command's exit code, each bounded ([`SUMMARY_CUT`], [`RESULT_LINES`]).
//! A tool's own input and output are recorded as captured, unmasked. Text that
//! is not a tool's own (a notification, a task subject, a failure's reason) goes
//! through [`masked_summary_line`] and [`masked_result_lines`], which mask it
//! first. Pure: the adapters decide which field of which tool is the summary;
//! this is what is done with it.

use std::collections::BTreeMap;

/// A summary, and each line of a result, is cut at this many characters.
pub const SUMMARY_CUT: usize = 120;
/// A result is its first this many (non-empty) lines.
pub const RESULT_LINES: usize = 5;
/// Past this many characters a line is not read further (a bound on the work,
/// not on what is kept).
const READ_BOUND: usize = 1000;

/// `line` bounded, then cut at [`SUMMARY_CUT`] characters (an ellipsis marks
/// the cut). With `mask`, every block that looks like a random token is
/// replaced by its marker (`[masked:N]`, rust-support's `secret-mask`) before
/// the cut, so a token is never kept in part.
fn tidy(line: &str, mask: bool) -> String {
    let bounded: String = line.trim().chars().take(READ_BOUND).collect();
    let said = if mask {
        secret_mask::mask(&bounded).text
    } else {
        bounded
    };
    if said.chars().count() <= SUMMARY_CUT {
        return said;
    }
    let mut cut: String = said.chars().take(SUMMARY_CUT).collect();
    cut.push('\u{2026}');
    cut
}

fn first_line(text: &str, mask: bool) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(|line| tidy(line, mask))
        .unwrap_or_default()
}

fn first_lines(text: &str, mask: bool) -> String {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .take(RESULT_LINES)
        .map(|line| tidy(line, mask))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The first non-empty line of a tool's `text`, cut: a summary. Empty when the
/// text has none.
pub fn summary_line(text: &str) -> String {
    first_line(text, false)
}

/// The first non-empty line of `text`, masked and cut: the summary of text that
/// is not a tool's own input or output.
pub fn masked_summary_line(text: &str) -> String {
    first_line(text, true)
}

/// The first [`RESULT_LINES`] non-empty lines of a tool's `text`, each cut,
/// joined by newlines. Empty when the text has none.
pub fn result_lines(text: &str) -> String {
    first_lines(text, false)
}

/// The first [`RESULT_LINES`] non-empty lines of `text`, each masked and cut:
/// the lines of text that is not a tool's own input or output.
pub fn masked_result_lines(text: &str) -> String {
    first_lines(text, true)
}

/// A search's summary: its `pattern` (quoted when `quoted`) and, when given,
/// `in <path>`. Empty without a pattern.
pub fn search_summary(pattern: &str, path: &str, quoted: bool) -> String {
    let pattern = summary_line(pattern);
    if pattern.is_empty() {
        return String::new();
    }
    let pattern = if quoted {
        format!("\"{pattern}\"")
    } else {
        pattern
    };
    match summary_line(path).as_str() {
        "" => pattern,
        path => format!("{pattern} in {path}"),
    }
}

/// The engine data of one call: `<engine>.summary` and `<engine>.result`
/// where they say something, and `<engine>.exit` for a command's exit code.
pub fn engine_data(
    engine: &str,
    summary: &str,
    result: &str,
    exit: Option<i64>,
) -> BTreeMap<String, String> {
    let mut data = BTreeMap::new();
    if !summary.is_empty() {
        data.insert(format!("{engine}.summary"), summary.to_string());
    }
    if !result.is_empty() {
        data.insert(format!("{engine}.result"), result.to_string());
    }
    if let Some(code) = exit {
        data.insert(format!("{engine}.exit"), code.to_string());
    }
    data
}

#[cfg(test)]
#[path = "tool_view.test.rs"]
mod tests;
