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
