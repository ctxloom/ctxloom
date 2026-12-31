//! What a command tells the person on the terminal: a line that is lost when nobody reads it. `eprintln!` panics when the standard error
//! is a pipe whose reader has gone (`2>&1 | head -1`), and a request that is told to end by a panic of its own telling is a request that
//! never says what became of it: nothing written to the terminal ends or blocks a request.

use std::io::Write;

/// `text` and a line end on `to`; what cannot be written is dropped.
pub(crate) fn line_to(to: &mut dyn Write, text: &str) {
    let _ = writeln!(to, "{text}");
    let _ = to.flush();
}

/// `text` on the standard error, as a line.
pub(crate) fn line(text: &str) {
    line_to(&mut std::io::stderr(), text);
}

/// `text` made safe to show: every control character (an escape sign, a line's end, a tab, a delete, a character of the C1 range) and every
/// character that turns or hides text is written out as `\xNN` or `\u{N}`, and what is longer than `max` characters is cut there, with
/// the number of characters that were cut. Everything that names what a box wrote (a file, a branch, a command, the words of a
/// program's error) is shown through this: the box's own text never reaches the terminal as it is.
pub(crate) fn visible(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut kept = 0usize;
    let mut total = 0usize;
    for c in text.chars() {
        total += 1;
        if kept >= max {
            continue;
        }
        kept += 1;
        match c {
            c if c.is_control() && u32::from(c) <= 0xff => {
                out.push_str(&format!("\\x{:02x}", u32::from(c)));
            }
            c if c.is_control() || turns_or_hides(c) => {
                out.push_str(&format!("\\u{{{:x}}}", u32::from(c)));
            }
            c => out.push(c),
        }
    }
    if total > kept {
        out.push_str(&format!("... ({} more characters)", total - kept));
    }
    out
}

/// Characters that are no control characters and still change what a terminal shows: the marks of direction, the zero-width ones, the
/// separators of lines and paragraphs and the byte order mark.
fn turns_or_hides(c: char) -> bool {
    matches!(
        c,
        '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
    )
}

/// `tell!("{x}")`: a line on the standard error, as `eprintln!` says it, but one that is dropped when it cannot be written.
macro_rules! tell {
    ($($arg:tt)*) => {
        $crate::tell::line(&format!($($arg)*))
    };
}
pub(crate) use tell;

/// `text` as it is, without a line end, on the standard error.
pub(crate) fn text(text: &str) {
    let mut err = std::io::stderr();
    let _ = err.write_all(text.as_bytes());
    let _ = err.flush();
}

/// `text` as it is, without a line end, on the standard output.
pub(crate) fn out(text: &str) {
    let mut out = std::io::stdout();
    let _ = out.write_all(text.as_bytes());
    let _ = out.flush();
}

#[cfg(test)]
#[path = "tell.test.rs"]
mod tests;
