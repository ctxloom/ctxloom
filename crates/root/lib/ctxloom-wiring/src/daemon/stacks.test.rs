//! The capture over a proc tree of the test's own, so what it reads is
//! forced and nothing depends on this machine's kernel.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::Duration;

use file_system::{Fs, Perms, Rooted};
use os::Mode;

use super::{capture, parse_stat, Limits, ThreadStat};

fn put(fs: &Rooted, path: &Path, text: &str) {
    fs.create_dir_all(path.parent().expect("a parent"), Mode::from_bits(0o755))
        .expect("dir");
    fs.write_atomic(path, text.as_bytes(), Perms::Exact(Mode::from_bits(0o644)))
        .expect("file");
}

/// `/proc/<pid>/task/<tid>/stat` as the kernel writes it: the comm may hold
/// spaces and parentheses; utime and stime are fields 14 and 15.
fn stat(tid: u32, comm: &str, state: char, ticks: u64) -> String {
    format!("{tid} ({comm}) {state} 1 1 1 0 -1 4194560 0 0 0 0 {ticks} 0 0 0 20 0 9 0 1 0 0\n")
}

fn thread(fs: &Rooted, tid: u32, comm: &str, state: char, ticks: u64, wchan: &str, stack: &str) {
    let dir = PathBuf::from(format!("/proc/42/task/{tid}"));
    put(fs, &dir.join("stat"), &stat(tid, comm, state, ticks));
    put(fs, &dir.join("wchan"), wchan);
    if !stack.is_empty() {
        put(fs, &dir.join("stack"), stack);
    }
}

fn limits() -> Limits {
    Limits {
        threads: 8,
        field: 64,
        within: Duration::from_secs(5),
    }
}

/// A thread's stat line yields its state and CPU ticks even when the command name holds spaces and
/// parentheses, and a line that is no stat yields nothing.
#[test]
fn a_stat_line_gives_its_state_and_cpu_ticks_whatever_the_comm_holds() {
    let line = stat(7, "tokio (rt) worker", 'S', 12);
    assert_eq!(
        parse_stat(&line),
        Some(ThreadStat {
            state: 'S',
            ticks: 12
        })
    );
    assert_eq!(parse_stat("garbage"), None);
}

/// A thread parked on a futex and one burning CPU look different in the capture: that is what tells
/// a mutex park from a spinning take.
#[test]
fn the_capture_tells_a_parked_thread_from_one_using_cpu() {
    let fs = Rooted::temp().expect("root");
    thread(&fs, 42, "ctxloom", 'S', 100, "futex_wait_queue\n", "");
    thread(
        &fs,
        43,
        "tokio-rt-worker",
        'R',
        500,
        "0\n",
        "[<0>] a\n[<0>] b\n",
    );
    let between = || {
        let dir = PathBuf::from("/proc/42/task/43");
        put(
            &fs,
            &dir.join("stat"),
            &stat(43, "tokio-rt-worker", 'R', 520),
        );
    };
    let lines = capture(&fs, Path::new("/proc"), 42, limits(), &between);
    let text = lines.join("\n");
    assert!(text.contains("pid 42"), "{text}");
    let parked = lines.iter().find(|l| l.contains("tid 42")).expect("42");
    assert!(
        parked.contains("state S")
            && parked.contains("cpu +0")
            && parked.contains("futex_wait_queue"),
        "{parked}"
    );
    let busy = lines.iter().find(|l| l.contains("tid 43")).expect("43");
    assert!(
        busy.contains("state R")
            && busy.contains("cpu +20")
            && busy.contains("tokio-rt-worker")
            && busy.contains("[<0>] a; [<0>] b"),
        "{busy}"
    );
}

/// A capture that read every thread inside its bounds says nothing about threads left unread: the
/// note is for a cut-short capture only.
#[test]
fn a_capture_that_read_every_thread_notes_none_unread() {
    let fs = Rooted::temp().expect("root");
    thread(&fs, 42, "ctxloom", 'S', 100, "futex_wait_queue\n", "");
    let lines = capture(&fs, Path::new("/proc"), 42, limits(), &|| {});
    assert!(lines.iter().any(|l| l.contains("tid 42")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("not read")), "{lines:?}");
}

/// A thread whose kernel stack cannot be read is still captured, with the stack left out, instead
/// of failing the capture.
#[test]
fn a_stack_that_cannot_be_read_is_left_out_not_an_error() {
    let fs = Rooted::temp().expect("root");
    thread(&fs, 42, "ctxloom", 'S', 1, "x\n", "");
    let lines = capture(&fs, Path::new("/proc"), 42, limits(), &|| {});
    assert!(lines.iter().any(|l| l.contains("tid 42")), "{lines:?}");
}

/// A process with no proc entry yields one line saying it cannot be read.
#[test]
fn a_process_with_no_proc_entry_says_so() {
    let fs = Rooted::temp().expect("root");
    let lines = capture(&fs, Path::new("/proc"), 42, limits(), &|| {});
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("cannot be read"), "{lines:?}");
}

/// The capture runs before a kill: its size is bounded, and says how many threads it left out.
#[test]
fn the_capture_reads_no_more_threads_than_its_limit_and_says_so() {
    let fs = Rooted::temp().expect("root");
    for tid in 42..52 {
        thread(&fs, tid, "w", 'S', 0, "futex\n", "");
    }
    let small = Limits {
        threads: 3,
        ..limits()
    };
    let lines = capture(&fs, Path::new("/proc"), 42, small, &|| {});
    assert_eq!(lines.iter().filter(|l| l.contains(" tid ")).count(), 3);
    assert!(
        lines.iter().any(|l| l.contains("7 threads not read")),
        "{lines:?}"
    );
}

/// A field longer than its limit is cut, so one huge kernel answer cannot bloat a capture line.
#[test]
fn a_long_field_is_cut_to_its_limit() {
    let fs = Rooted::temp().expect("root");
    thread(&fs, 42, "w", 'S', 0, &"x".repeat(10_000), "");
    let lines = capture(&fs, Path::new("/proc"), 42, limits(), &|| {});
    assert!(lines.iter().all(|l| l.len() < 400), "{lines:?}");
}

/// A kernel that answers slowly cannot hold the kill past its grace: past the time bound the rest
/// is left unread, and the capture says so.
#[test]
fn a_spent_time_bound_stops_the_reading() {
    let fs = Rooted::temp().expect("root");
    for tid in 42..46 {
        thread(&fs, tid, "w", 'S', 0, "futex\n", "");
    }
    let spent = Limits {
        within: Duration::ZERO,
        ..limits()
    };
    let lines = capture(&fs, Path::new("/proc"), 42, spent, &|| {});
    assert!(lines.iter().any(|l| l.contains("time bound")), "{lines:?}");
    assert!(lines.iter().filter(|l| l.contains(" tid ")).count() < 4);
}

/// The pause between the two CPU samples is taken once for the whole capture, not once per thread.
#[test]
fn the_pause_between_the_two_samples_is_taken_once() {
    let fs = Rooted::temp().expect("root");
    thread(&fs, 42, "w", 'S', 0, "futex\n", "");
    thread(&fs, 43, "w", 'S', 0, "futex\n", "");
    let paused = Cell::new(0);
    capture(&fs, Path::new("/proc"), 42, limits(), &|| {
        paused.set(paused.get() + 1)
    });
    assert_eq!(paused.get(), 1);
}
