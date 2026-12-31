//! A line that cannot be written is dropped, and nothing panics.

use std::io::{Error, ErrorKind, Write};

use super::line_to;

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
