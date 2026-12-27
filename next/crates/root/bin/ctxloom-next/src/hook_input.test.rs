use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

use super::*;

/// A pipe: the end that is read, and the end that is written to.
fn pipe() -> (OwnedFd, std::fs::File) {
    let mut ends = [0; 2];
    // SAFETY: pipe fills two integers.
    assert_eq!(unsafe { libc::pipe(ends.as_mut_ptr()) }, 0);
    // SAFETY: both are new descriptors of ours, owned by nobody else.
    unsafe {
        (
            OwnedFd::from_raw_fd(ends[0]),
            std::fs::File::from_raw_fd(ends[1]),
        )
    }
}

/// An event written whole and then closed is read whole, and nothing is said of it.
#[test]
fn an_event_that_ends_is_read_whole() {
    let (read_end, mut write_end) = pipe();
    write_end.write_all(b"{\"event\":1}").unwrap();
    drop(write_end);
    let input = read(read_end.as_raw_fd(), Duration::from_secs(5), 1024);
    assert_eq!(
        input,
        Input {
            bytes: b"{\"event\":1}".to_vec(),
            cut: None
        }
    );
}

/// An agent that writes the event and keeps the pipe open is not waited for past the bound: what it wrote is passed on, and
/// the cut is named.
#[test]
fn an_input_that_does_not_end_is_cut_at_the_bound_with_what_was_read() {
    let (read_end, mut write_end) = pipe();
    write_end.write_all(b"{\"event\":1}").unwrap();
    let began = Instant::now();
    let input = read(read_end.as_raw_fd(), Duration::from_millis(100), 1024);
    assert!(began.elapsed() < Duration::from_secs(2));
    assert_eq!(input.bytes, b"{\"event\":1}");
    assert_eq!(input.cut, Some(Cut::NotEnded { seconds: 0 }));
    drop(write_end);
}

/// An input that says nothing at all and does not end is cut, empty.
#[test]
fn a_silent_input_is_cut_empty() {
    let (read_end, write_end) = pipe();
    let input = read(read_end.as_raw_fd(), Duration::from_millis(50), 1024);
    assert!(input.bytes.is_empty());
    assert!(matches!(input.cut, Some(Cut::NotEnded { .. })));
    drop(write_end);
}

/// An input longer than the most is cut at the most, and says so.
#[test]
fn an_input_past_the_most_is_cut_there() {
    let (read_end, mut write_end) = pipe();
    write_end.write_all(&[b'x'; 100]).unwrap();
    drop(write_end);
    let input = read(read_end.as_raw_fd(), Duration::from_secs(5), 64);
    assert_eq!(input.bytes.len(), 64);
    assert_eq!(input.cut, Some(Cut::TooLong { most: 64 }));
    assert!(input.cut.unwrap().why().contains("64"));
}
