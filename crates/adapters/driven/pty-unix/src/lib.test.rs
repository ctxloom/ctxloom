//! The pseudo-terminal port's contract, held against this adapter with a
//! tiny fixture program, `/bin/sh -c <script>`. The checks use the port's
//! traits only, so another adapter's tests can hold it to the same.
//!
//! In a build without the pty (the `pty-process` feature off) the adapter
//! refuses every spawn as unsupported; each contract test is then IGNORED
//! (nextest lists it as not run; run anyway, it fails at its first spawn),
//! and `a_build_without_the_pty_refuses_as_unsupported` checks the refusal.
//! The test gates turn the feature on, on Linux (the justfile's
//! `test_feature_rules`).

use std::ffi::OsString;
use std::io;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use pty_ports::{Chunk, Exit, PseudoTerminal, PseudoTerminals, Size, Spawn};

use super::UnixTerminals;

const SIZE: Size = Size {
    columns: 100,
    rows: 40,
};
const LIMIT: Duration = Duration::from_secs(10);

/// `/bin/sh -c script`, in `/`, with only `PATH` set.
fn sh(script: &str) -> Spawn {
    Spawn {
        program: "/bin/sh".into(),
        args: vec!["-c".into(), script.into()],
        env: vec![("PATH".into(), "/usr/bin:/bin".into())],
        cwd: Some("/".into()),
        size: SIZE,
    }
}

/// The adapter under test.
fn adapter() -> UnixTerminals {
    UnixTerminals
}

/// A started program, its output read on a thread of its own into a
/// channel.
struct Run {
    term: Box<dyn PseudoTerminal>,
    chunks: mpsc::Receiver<io::Result<Option<Chunk>>>,
    seen: Vec<Chunk>,
    closed: bool,
}

fn start(adapter: &dyn PseudoTerminals, spawn: &Spawn) -> Run {
    let mut term = adapter.spawn(spawn).expect("spawned");
    let mut output = term.output().expect("the output, the first time");
    let (send, chunks) = mpsc::channel();
    std::thread::spawn(move || loop {
        let next = output.next_chunk();
        let last = !matches!(next, Ok(Some(_)));
        if send.send(next).is_err() || last {
            return;
        }
    });
    Run {
        term,
        chunks,
        seen: Vec::new(),
        closed: false,
    }
}

impl Run {
    fn text(&self) -> String {
        let bytes: Vec<u8> = self.seen.iter().flat_map(|c| c.bytes.clone()).collect();
        String::from_utf8_lossy(&bytes).into_owned()
    }

    /// Read until `until` holds of the text, or the terminal closes, or the
    /// limit; whether it held.
    fn read_until(&mut self, until: impl Fn(&str) -> bool) -> bool {
        let deadline = Instant::now() + LIMIT;
        while !until(&self.text()) {
            let now = Instant::now();
            if self.closed || now >= deadline {
                return false;
            }
            match self.chunks.recv_timeout(deadline - now) {
                Ok(Ok(Some(chunk))) => self.seen.push(chunk),
                Ok(Ok(None)) | Err(mpsc::RecvTimeoutError::Disconnected) => self.closed = true,
                Ok(Err(e)) => panic!("reading the terminal: {e}"),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
        true
    }

    fn expect(&mut self, text: &str) {
        assert!(
            self.read_until(|seen| seen.contains(text)),
            "{text:?} never came; the terminal printed {:?}",
            self.text()
        );
    }

    fn read_to_close(&mut self) {
        self.read_until(|_| false);
        assert!(self.closed, "the terminal never closed: {:?}", self.text());
    }
}

/// Without the `pty-process` feature every spawn is refused as Unsupported, naming the feature.
#[cfg(not(feature = "pty-process"))]
#[test]
fn a_build_without_the_pty_refuses_as_unsupported() {
    let refused = UnixTerminals.spawn(&sh("exit 0")).err().expect("refused");
    assert_eq!(refused.kind(), io::ErrorKind::Unsupported);
    assert!(refused.to_string().contains("pty-process"), "{refused}");
}

/// The terminal starts at the columns and rows the spawn asked for.
#[test]
#[cfg_attr(
    not(feature = "pty-process"),
    ignore = "needs the pty: this crate's `pty-process` feature"
)]
fn the_terminal_is_the_size_it_was_spawned_at() {
    let adapter = adapter();
    let mut run = start(&adapter, &sh("stty size"));
    run.expect("40 100");
}

/// The program gets its arguments, only the environment it was given, and its working directory.
#[test]
#[cfg_attr(
    not(feature = "pty-process"),
    ignore = "needs the pty: this crate's `pty-process` feature"
)]
fn the_program_gets_its_arguments_its_environment_alone_and_its_directory() {
    let adapter = adapter();
    let mut spawn = sh(r#"printf '<%s|%s|%s|%s>' "$1" "$GREETING" "${HOME-none}" "$(pwd)""#);
    spawn
        .args
        .extend([OsString::from("sh"), "first arg".into()]);
    spawn.env.push(("GREETING".into(), "hello".into()));
    spawn.cwd = Some("/usr".into());
    let mut run = start(&adapter, &spawn);
    run.expect(">");
    assert!(
        run.text().contains("<first arg|hello|none|/usr>"),
        "{:?}",
        run.text()
    );
}

/// When the environment names a variable twice, the later value wins.
#[test]
#[cfg_attr(
    not(feature = "pty-process"),
    ignore = "needs the pty: this crate's `pty-process` feature"
)]
fn a_later_variable_of_the_same_name_wins() {
    let adapter = adapter();
    let mut spawn = sh(r#"printf '<%s>' "$WHO""#);
    spawn.env.push(("WHO".into(), "first".into()));
    spawn.env.push(("WHO".into(), "second".into()));
    let mut run = start(&adapter, &spawn);
    run.expect("<second>");
}

/// Bytes written to the terminal reach the program as typed keys.
#[test]
#[cfg_attr(
    not(feature = "pty-process"),
    ignore = "needs the pty: this crate's `pty-process` feature"
)]
fn what_is_typed_reaches_the_program_as_keys() {
    let adapter = adapter();
    let mut run = start(
        &adapter,
        &sh(r#"printf 'name? '; read name; printf '<hi %s>' "$name""#),
    );
    run.expect("name?");
    run.term.write(b"alice\r").expect("typed");
    run.expect("<hi alice>");
}

/// Each output chunk is stamped with its arrival time, and the stamps never go backwards.
#[test]
#[cfg_attr(
    not(feature = "pty-process"),
    ignore = "needs the pty: this crate's `pty-process` feature"
)]
fn each_chunk_carries_when_it_came() {
    let adapter = adapter();
    let mut run = start(&adapter, &sh("printf one; sleep 0.5; printf two"));
    run.expect("two");
    let at = |text: &str| {
        run.seen
            .iter()
            .find(|c| String::from_utf8_lossy(&c.bytes).contains(text))
            .map(|c| c.at)
            .expect("a chunk")
    };
    let (one, two) = (at("one"), at("two"));
    assert!(
        two >= one + Duration::from_millis(400),
        "{one:?} then {two:?}"
    );
    let times: Vec<Duration> = run.seen.iter().map(|c| c.at).collect();
    assert!(times.windows(2).all(|w| w[0] <= w[1]), "{times:?}");
}

/// Resizing the terminal signals the program with the new size.
#[test]
#[cfg_attr(
    not(feature = "pty-process"),
    ignore = "needs the pty: this crate's `pty-process` feature"
)]
fn a_resize_reaches_the_program() {
    let adapter = adapter();
    let mut run = start(
        &adapter,
        &sh("trap 'stty size' WINCH; echo ready; i=0; while [ $i -lt 100 ]; do sleep 0.1; i=$((i+1)); done"),
    );
    run.expect("ready");
    run.term
        .resize(Size {
            columns: 50,
            rows: 10,
        })
        .expect("resized");
    run.expect("10 50");
}

/// The program's exit code is reported as its own, and the terminal then closes after delivering its output.
#[test]
#[cfg_attr(
    not(feature = "pty-process"),
    ignore = "needs the pty: this crate's `pty-process` feature"
)]
fn the_exit_code_is_the_programs_own_and_the_terminal_then_closes() {
    let adapter = adapter();
    let mut run = start(&adapter, &sh("echo bye; exit 7"));
    assert_eq!(
        run.term.wait(LIMIT).expect("waited"),
        Some(Exit { code: Some(7) })
    );
    run.read_to_close();
    assert!(run.text().contains("bye"), "{:?}", run.text());
}

/// Waiting on a program that is still running returns none when the limit passes, rather than blocking.
#[test]
#[cfg_attr(
    not(feature = "pty-process"),
    ignore = "needs the pty: this crate's `pty-process` feature"
)]
fn a_wait_on_a_running_program_ends_at_its_limit() {
    let adapter = adapter();
    let mut run = start(&adapter, &sh("sleep 5"));
    let started = Instant::now();
    assert_eq!(
        run.term.wait(Duration::from_millis(200)).expect("waited"),
        None
    );
    assert!(started.elapsed() < Duration::from_secs(3));
}

/// A killed program ends with no exit code and its terminal closes; killing it again is not an error.
#[test]
#[cfg_attr(
    not(feature = "pty-process"),
    ignore = "needs the pty: this crate's `pty-process` feature"
)]
fn a_killed_program_ends_with_no_code_and_its_terminal_closes() {
    let adapter = adapter();
    let mut run = start(&adapter, &sh("echo up; sleep 30"));
    run.expect("up");
    run.term.kill().expect("killed");
    assert_eq!(
        run.term.wait(LIMIT).expect("waited"),
        Some(Exit { code: None })
    );
    run.read_to_close();
    run.term
        .kill()
        .expect("killing an ended program is no error");
}

/// The output stream can be taken only once.
#[test]
#[cfg_attr(
    not(feature = "pty-process"),
    ignore = "needs the pty: this crate's `pty-process` feature"
)]
fn the_output_is_taken_once() {
    let adapter = adapter();
    let mut term = adapter.spawn(&sh("exit 0")).expect("spawned");
    assert!(term.output().is_some());
    assert!(term.output().is_none());
}

/// Once the terminal has closed, further reads keep answering closed.
#[test]
#[cfg_attr(
    not(feature = "pty-process"),
    ignore = "needs the pty: this crate's `pty-process` feature"
)]
fn a_closed_terminal_stays_closed() {
    let adapter = adapter();
    let mut term = adapter.spawn(&sh("exit 0")).expect("spawned");
    let mut output = term.output().expect("the output");
    let deadline = Instant::now() + LIMIT;
    while output.next_chunk().expect("read").is_some() {
        assert!(Instant::now() < deadline, "never closed");
    }
    assert!(output.next_chunk().expect("read").is_none());
}

/// A missing program is a real spawn error, not the Unsupported refusal of a build without the pty.
#[test]
#[cfg_attr(
    not(feature = "pty-process"),
    ignore = "needs the pty: this crate's `pty-process` feature"
)]
fn a_program_that_is_not_there_is_an_error_not_unsupported() {
    let adapter = adapter();
    let mut spawn = sh("");
    spawn.program = "/nonexistent/program".into();
    let failed = adapter.spawn(&spawn).err().expect("not started");
    assert_ne!(failed.kind(), io::ErrorKind::Unsupported, "{failed}");
}
