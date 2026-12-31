//! A line that cannot be written is dropped, and nothing panics.

use std::io::{Error, ErrorKind, Write};

use super::{line_to, visible};

struct Gone;

impl Write for Gone {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(Error::from(ErrorKind::BrokenPipe))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Err(Error::from(ErrorKind::BrokenPipe))
    }
}

#[test]
fn a_line_to_a_pipe_whose_reader_has_gone_is_dropped_and_nothing_panics() {
    line_to(&mut Gone, "the start failed: why");
}

#[test]
fn a_line_to_a_writer_is_the_text_and_a_line_end() {
    let mut got = Vec::new();
    line_to(&mut got, "worktree: branch x");
    assert_eq!(got, b"worktree: branch x\n");
}

#[test]
fn what_the_box_wrote_is_shown_with_its_control_characters_made_visible() {
    let shown = visible("a\x1b[2Jb\nc\td\u{7f}e\u{9b}f\u{202e}g", 100);
    assert_eq!(shown, "a\\x1b[2Jb\\x0ac\\x09d\\x7fe\\x9bf\\u{202e}g");
    assert!(!shown.chars().any(char::is_control));
}

#[test]
fn what_the_box_wrote_is_cut_to_a_length_and_says_how_much_was_cut() {
    assert_eq!(visible("short", 10), "short");
    assert_eq!(visible("abcdefghij", 10), "abcdefghij");
    let shown = visible(&"x".repeat(1000), 10);
    assert_eq!(
        shown,
        format!("{}... (990 more characters)", "x".repeat(10))
    );
    // A cut never falls inside a character, and what is cut off is counted after the escapes are made.
    assert!(visible(&"\u{e9}".repeat(20), 5).starts_with("\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}..."));
}
