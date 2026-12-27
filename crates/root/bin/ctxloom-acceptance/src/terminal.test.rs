//! A program on a real pseudo-terminal of a fixed size, for the steps that
//! drive a screen as a person does (j003000, the Quick Start journey): what
//! it draws is read as a terminal shows it, and keys are sent as typed.
//!
//! One reader thread takes every chunk the terminal prints and tees it into
//! the raw byte log (each chunk with when it came, what a recording is made
//! of) and into a `vt100` parser, the screen. The steps wait on the SCREEN's
//! text, each wait with a time limit ([`Term::wait_for`], [`Term::expect`]),
//! or for the program to fall quiet ([`Term::quiet`]); a wait that runs out
//! panics with the screen as it stood ([`Term::dump`]). Enter is `\r`, sent
//! by itself ([`Term::enter`]), never with the text before it.
//!
//! The terminal is the pseudo-terminal port's (`pty_ports`): this file
//! depends on the port alone, and the adapter is picked by cargo feature
//! ([`adapter`]): `pty-unix`, a Unix pty (the `pty-unix` crate, on
//! `pty-process`). A build with no pty feature has no terminal, and a test
//! that needs one is IGNORED there (`#[cfg_attr(not(feature = "pty-unix"),
//! ignore = ...)]`, on j003000's feature test and on the tests below), so
//! nextest lists it as not run. Run anyway (`--run-ignored`), or on an
//! adapter that cannot make a terminal, [`Term::start`] FAILS, saying why
//! ([`unavailable`]): a terminal test never passes unrun.
//!
//! A secret the run must not show (a token) is given to the terminal
//! ([`Term::secrets`]): the reader looks for it on every screen it draws, so
//! text a program assembles with cursor movement, which no scan of the raw
//! bytes sees, is caught too ([`Term::leaked`]).

use std::ffi::OsString;
use std::num::NonZeroU16;
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use pty_ports::{Chunk, Output, PseudoTerminal, PseudoTerminals, Size, Spawn};

use crate::tests::files;

/// The pseudo-terminal adapter this build was given, by cargo feature.
#[cfg(feature = "pty-unix")]
fn adapter() -> Option<Box<dyn PseudoTerminals>> {
    Some(Box::new(pty_unix::UnixTerminals))
}

/// The pseudo-terminal adapter this build was given: none.
#[cfg(not(feature = "pty-unix"))]
fn adapter() -> Option<Box<dyn PseudoTerminals>> {
    None
}

/// Why this build has no terminal, if it has none.
pub(crate) fn unavailable() -> Option<String> {
    adapter().is_none().then(|| {
        "this build has no pseudo-terminal adapter: build the ctxloom crate with its `pty-unix` feature (`--features ctxloom/pty-unix`)".to_string()
    })
}

/// One thing that passed through the terminal, for a recording: what it
/// printed, as read, or what was typed to it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Io {
    Output(Vec<u8>),
    Input(String),
}

/// What the reader has seen, shared with the steps.
struct Seen {
    screen: vt100::Parser,
    /// Every chunk, in order, with its time since the spawn.
    raw: Vec<Chunk>,
    /// Every chunk read and every key sent, in order, each with when it
    /// happened on one clock, since [`Seen::started`] (the chunks' own
    /// times are the adapter's, from a moment of its own).
    log: Vec<(Duration, Io)>,
    started: Instant,
    /// When the last chunk came (the start, before any).
    last: Instant,
    /// When a key was last sent: quiet is counted from it too, so a wait
    /// after a key gives the program the time to answer it.
    keyed: Instant,
    /// The terminal closed: the program and everything holding it ended.
    closed: bool,
    secrets: Vec<String>,
    /// A secret was drawn on the screen.
    leaked: bool,
}

/// A program running on a pseudo-terminal.
pub(crate) struct Term {
    /// The program on its terminal; dropping it kills the program.
    term: Box<dyn PseudoTerminal>,
    seen: Arc<(Mutex<Seen>, Condvar)>,
    columns: u16,
    rows: u16,
    /// The exit code, once it was waited for.
    exited: Option<Option<i32>>,
}

impl Term {
    /// Start `program` (its arguments, environment and directory as the
    /// command holds them; its standard streams are the terminal's) on a
    /// terminal of `columns` by `rows`.
    pub(crate) fn start(program: &Command, (columns, rows): (u16, u16)) -> Term {
        let Some(adapter) = adapter() else {
            panic!("{}", unavailable().unwrap_or_default());
        };
        // The test's temporary root and lifeline, as every spawn hands them
        // on; the program's own environment, after, may say them.
        let mut env: Vec<(OsString, OsString)> = vec![
            ("TMPDIR".into(), crate::tests::temp_root().into()),
            (
                crate::tests::LIFELINE.into(),
                crate::tests::lifeline().into(),
            ),
        ];
        env.extend(
            program
                .get_envs()
                .filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned()))),
        );
        // The log's clock starts before the spawn, so nothing is before it.
        let started = Instant::now();
        let spawn = Spawn {
            program: program.get_program().to_owned(),
            args: program.get_args().map(ToOwned::to_owned).collect(),
            env,
            cwd: program.get_current_dir().map(ToOwned::to_owned),
            size: Size { columns, rows },
        };
        let mut term = adapter
            .spawn(&spawn)
            .unwrap_or_else(|e| panic!("starting {:?} on a pseudo-terminal: {e}", spawn.program));
        let out = term.output().expect("a new terminal's output");
        let now = Instant::now();
        let seen = Arc::new((
            Mutex::new(Seen {
                screen: vt100::Parser::new(nonzero(rows), nonzero(columns), 0),
                raw: Vec::new(),
                log: Vec::new(),
                started,
                last: now,
                keyed: now,
                closed: false,
                secrets: Vec::new(),
                leaked: false,
            }),
            Condvar::new(),
        ));
        let shared = Arc::clone(&seen);
        std::thread::spawn(move || read_all(out, &shared));
        Term {
            term,
            seen,
            columns,
            rows,
            exited: None,
        }
    }

    fn lock(&self) -> MutexGuard<'_, Seen> {
        self.seen
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Type `text` (no Enter: [`Term::enter`] is its own key).
    pub(crate) fn send(&mut self, text: &str) {
        self.term
            .write(text.as_bytes())
            .unwrap_or_else(|e| panic!("typing {text:?}: {e}\n{}", self.dump("the keys")));
        let mut seen = self.lock();
        seen.keyed = Instant::now();
        let at = seen.started.elapsed();
        seen.log.push((at, Io::Input(text.to_string())));
    }

    /// Press Enter: `\r`, by itself.
    pub(crate) fn enter(&mut self) {
        self.send("\r");
    }

    /// Give the terminal the values that must never be drawn: each screen
    /// from now on is searched for them.
    pub(crate) fn secrets(&self, values: &[String]) {
        let mut seen = self.lock();
        seen.secrets
            .extend(values.iter().filter(|v| !v.is_empty()).cloned());
    }

    /// Whether a secret was drawn on any screen.
    pub(crate) fn leaked(&self) -> bool {
        self.lock().leaked
    }

    /// The screen's text, row by row, trailing blanks trimmed.
    pub(crate) fn screen(&self) -> String {
        screen_text(self.lock().screen.screen())
    }

    /// The text of the row the cursor is on, trailing blanks trimmed.
    pub(crate) fn cursor_row(&self) -> String {
        cursor_row(self.lock().screen.screen())
    }

    /// Whether the terminal closed: the program, and all that held it, ended.
    pub(crate) fn closed(&self) -> bool {
        self.lock().closed
    }

    /// Everything the terminal printed, as it printed it.
    pub(crate) fn raw(&self) -> Vec<u8> {
        self.lock()
            .raw
            .iter()
            .flat_map(|chunk| chunk.bytes.iter().copied())
            .collect()
    }

    /// The session as it ran, for a recording: when the log's clock started
    /// (just before the spawn), and every chunk read and key sent, in
    /// order, each with its time on that clock.
    pub(crate) fn session(&self) -> (Instant, Vec<(Duration, Io)>) {
        let seen = self.lock();
        (seen.started, seen.log.clone())
    }

    /// The terminal's size: columns, rows.
    pub(crate) fn size(&self) -> (u16, u16) {
        (self.columns, self.rows)
    }

    /// Wait, at most `within`, until `until` holds of the screen; panic
    /// naming `what` with the screen ([`Term::dump`]) when it never does, or
    /// when the terminal closed without it.
    pub(crate) fn wait_for(
        &self,
        what: &str,
        within: Duration,
        until: impl Fn(&vt100::Screen) -> bool,
    ) {
        let deadline = Instant::now() + within;
        let mut seen = self.lock();
        loop {
            if until(seen.screen.screen()) {
                return;
            }
            let now = Instant::now();
            if seen.closed || now >= deadline {
                let why = if seen.closed {
                    "the terminal closed"
                } else {
                    "time ran out"
                };
                drop(seen);
                panic!("{why} waiting for {what}\n{}", self.dump(what));
            }
            seen = self
                .seen
                .1
                .wait_timeout(seen, deadline - now)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
    }

    /// Wait, at most `within`, until `text` is on the screen.
    pub(crate) fn expect(&self, text: &str, within: Duration) {
        self.wait_for(&format!("{text:?} on the screen"), within, |screen| {
            screen_text(screen).contains(text)
        });
    }

    /// Wait, at most `within`, until the cursor's row reads `row` exactly
    /// (trailing blanks trimmed): a shell's prompt, waiting on its user.
    pub(crate) fn expect_cursor_row(&self, row: &str, within: Duration) {
        self.wait_for(
            &format!("the cursor's row to read {row:?}"),
            within,
            |screen| cursor_row(screen) == row,
        );
    }

    /// Wait, at most `within`, until nothing has been printed for `still`
    /// (the program is waiting on its user, or done drawing); a terminal
    /// that closed is quiet.
    pub(crate) fn quiet(&self, still: Duration, within: Duration) {
        let deadline = Instant::now() + within;
        loop {
            let (last, closed) = {
                let seen = self.lock();
                (seen.last.max(seen.keyed), seen.closed)
            };
            let now = Instant::now();
            if closed || now.duration_since(last) >= still {
                return;
            }
            if now >= deadline {
                let what = format!("{} ms of quiet", still.as_millis());
                panic!("time ran out waiting for {what}\n{}", self.dump(&what));
            }
            std::thread::sleep((still - now.duration_since(last)).min(deadline - now));
        }
    }

    /// Wait, at most `within`, for the program to end: its exit code (none
    /// for a signal).
    pub(crate) fn exit(&mut self, within: Duration) -> Option<i32> {
        if let Some(code) = self.exited {
            return code;
        }
        match self.term.wait(within) {
            Ok(Some(exit)) => {
                // What it printed last is read before the exit is said.
                self.wait_closed(Duration::from_secs(5));
                self.exited = Some(exit.code);
                exit.code
            }
            Ok(None) => panic!(
                "the program did not end within {}s\n{}",
                within.as_secs(),
                self.dump("its end")
            ),
            Err(e) => panic!("waiting for the program: {e}"),
        }
    }

    /// Wait, at most `within`, for the reader to see the terminal close.
    fn wait_closed(&self, within: Duration) {
        let deadline = Instant::now() + within;
        let mut seen = self.lock();
        while !seen.closed {
            let now = Instant::now();
            if now >= deadline {
                return;
            }
            seen = self
                .seen
                .1
                .wait_timeout(seen, deadline - now)
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .0;
        }
    }

    /// The screen as it stands, for a failure message: what was waited
    /// for, the size and the cursor, then each row between bars. A declared
    /// secret is never shown.
    pub(crate) fn dump(&self, waiting_for: &str) -> String {
        let seen = self.lock();
        let screen = seen.screen.screen();
        let (row, col) = screen.cursor_position();
        let mut text = format!(
            "--- the screen ({} columns, {} rows; cursor at row {row}, column {col}; {} bytes in {:.1}s), waiting for {waiting_for} ---\n",
            self.columns,
            self.rows,
            seen.raw.iter().map(|c| c.bytes.len()).sum::<usize>(),
            seen.last.duration_since(seen.started).as_secs_f64(),
        );
        for line in screen.rows(0, self.columns) {
            text.push('|');
            text.push_str(line.trim_end());
            text.push('\n');
        }
        text.push_str("--- end of the screen ---");
        for secret in &seen.secrets {
            text = text.replace(secret.as_str(), "[secret]");
        }
        text
    }
}

fn nonzero(n: u16) -> NonZeroU16 {
    NonZeroU16::new(n).expect("a terminal of at least one row and column")
}

/// The screen's text, row by row, trailing blanks trimmed.
fn screen_text(screen: &vt100::Screen) -> String {
    let (_, columns) = screen.size();
    screen
        .rows(0, columns.get())
        .map(|row| row.trim_end().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The text of the cursor's row, trailing blanks trimmed.
fn cursor_row(screen: &vt100::Screen) -> String {
    let (_, columns) = screen.size();
    let (row, _) = screen.cursor_position();
    screen
        .rows(0, columns.get())
        .nth(usize::from(row))
        .map(|text| text.trim_end().to_string())
        .unwrap_or_default()
}

/// The reader: each chunk into the log and the screen, until the terminal
/// closes.
fn read_all(mut out: Box<dyn Output>, seen: &(Mutex<Seen>, Condvar)) {
    loop {
        let read = out.next_chunk();
        let mut state = seen
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match read {
            Ok(None) | Err(_) => {
                state.closed = true;
                seen.1.notify_all();
                return;
            }
            Ok(Some(chunk)) => {
                state.screen.process(&chunk.bytes);
                state.last = Instant::now();
                let at = state.started.elapsed();
                state.log.push((at, Io::Output(chunk.bytes.clone())));
                state.raw.push(chunk);
                if !state.secrets.is_empty() {
                    let text = state.screen.screen().contents();
                    if state.secrets.iter().any(|s| text.contains(s.as_str())) {
                        state.leaked = true;
                    }
                }
                seen.1.notify_all();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake program: `sh -c script`.
    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command.env("PATH", crate::tests::host_var("PATH").unwrap_or_default());
        command
    }

    const SIZE: (u16, u16) = (100, 40);
    const SECOND: Duration = Duration::from_secs(1);

    /// Whether the host's fake programs are sh scripts; says SKIP when not.
    /// A build without a pseudo-terminal ignores these tests instead (their
    /// `cfg_attr`), and one run anyway fails at [`Term::start`].
    fn here() -> bool {
        files::unix_only()
    }

    /// A program started on the test terminal sees the rows and columns it was given.
    #[test]
    #[cfg_attr(
        not(feature = "pty-unix"),
        ignore = "needs a pseudo-terminal: the ctxloom crate's `pty-unix` feature"
    )]
    fn the_terminal_is_the_size_it_was_given() {
        if !here() {
            return;
        }
        let term = Term::start(&sh("stty size; sleep 5"), SIZE);
        term.expect("40 100", 10 * SECOND);
    }

    /// The screen shows what is left after the program redraws text, while the raw log keeps every byte as printed.
    #[test]
    #[cfg_attr(
        not(feature = "pty-unix"),
        ignore = "needs a pseudo-terminal: the ctxloom crate's `pty-unix` feature"
    )]
    fn the_screen_is_read_as_a_terminal_draws_it() {
        if !here() {
            return;
        }
        // Text drawn, then overwritten by moving the cursor back to it:
        // only the screen says what is left.
        let term = Term::start(
            &sh("printf 'hello world'; printf '\\033[1;1Hjello'; sleep 5"),
            SIZE,
        );
        term.expect("jello world", 10 * SECOND);
        assert!(!term.screen().contains("hello"), "{}", term.screen());
        assert!(
            String::from_utf8_lossy(&term.raw()).contains("hello world"),
            "the raw log holds every byte as printed"
        );
    }

    /// Keys sent reach the program, and Enter arrives as a carriage return the program reads as a line end.
    #[test]
    #[cfg_attr(
        not(feature = "pty-unix"),
        ignore = "needs a pseudo-terminal: the ctxloom crate's `pty-unix` feature"
    )]
    fn keys_reach_the_program_and_enter_is_a_carriage_return() {
        if !here() {
            return;
        }
        let mut term = Term::start(
            &sh("printf 'name? '; read name; echo \"hi $name\"; sleep 5"),
            SIZE,
        );
        term.expect("name?", 10 * SECOND);
        term.send("alice");
        term.enter();
        term.expect("hi alice", 10 * SECOND);
    }

    /// The cursor's row is the line the program is waiting on, not an earlier one.
    #[test]
    #[cfg_attr(
        not(feature = "pty-unix"),
        ignore = "needs a pseudo-terminal: the ctxloom crate's `pty-unix` feature"
    )]
    fn the_cursor_row_is_the_question_being_asked() {
        if !here() {
            return;
        }
        let term = Term::start(
            &sh("echo first; printf 'Keep it? [Y/n] '; read a; sleep 5"),
            SIZE,
        );
        term.expect("[Y/n]", 10 * SECOND);
        term.quiet(Duration::from_millis(300), 10 * SECOND);
        assert_eq!(term.cursor_row(), "Keep it? [Y/n]");
    }

    /// A wait on the cursor's row is satisfied only by the prompt where the cursor sits, not by the same text earlier on screen.
    #[test]
    #[cfg_attr(
        not(feature = "pty-unix"),
        ignore = "needs a pseudo-terminal: the ctxloom crate's `pty-unix` feature"
    )]
    fn a_prompt_is_waited_for_on_the_cursors_row() {
        if !here() {
            return;
        }
        let term = Term::start(
            &sh("echo '$ not this one'; sleep 0.5; printf '$ '; sleep 5"),
            SIZE,
        );
        term.expect_cursor_row("$", 10 * SECOND);
        assert!(
            term.screen().contains("$ not this one"),
            "{}",
            term.screen()
        );
    }

    /// A wait that runs out fails saying so, naming what it waited for and showing the screen.
    #[test]
    #[cfg_attr(
        not(feature = "pty-unix"),
        ignore = "needs a pseudo-terminal: the ctxloom crate's `pty-unix` feature"
    )]
    fn a_wait_that_runs_out_panics_with_the_screen() {
        if !here() {
            return;
        }
        let term = Term::start(&sh("echo on-screen; sleep 5"), SIZE);
        term.expect("on-screen", 10 * SECOND);
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            term.expect("never drawn", Duration::from_millis(200));
        }))
        .expect_err("the wait runs out");
        let message = failed.downcast_ref::<String>().cloned().unwrap_or_default();
        assert!(message.contains("time ran out"), "{message}");
        assert!(message.contains("\"never drawn\""), "{message}");
        assert!(message.contains("|on-screen"), "{message}");
    }

    /// A wait on a program that has exited fails at once instead of sitting out its limit.
    #[test]
    #[cfg_attr(
        not(feature = "pty-unix"),
        ignore = "needs a pseudo-terminal: the ctxloom crate's `pty-unix` feature"
    )]
    fn a_wait_on_a_terminal_that_closed_fails_at_once() {
        if !here() {
            return;
        }
        let mut term = Term::start(&sh("echo bye"), SIZE);
        assert_eq!(term.exit(10 * SECOND), Some(0));
        let started = Instant::now();
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            term.expect("never drawn", 30 * SECOND);
        }));
        assert!(failed.is_err());
        assert!(started.elapsed() < 10 * SECOND, "it waited out its limit");
    }

    /// A wait for quiet returns only once the program has stopped printing.
    #[test]
    #[cfg_attr(
        not(feature = "pty-unix"),
        ignore = "needs a pseudo-terminal: the ctxloom crate's `pty-unix` feature"
    )]
    fn quiet_waits_for_the_output_to_stop() {
        if !here() {
            return;
        }
        let term = Term::start(
            &sh("for i in 1 2 3 4 5; do echo tick$i; sleep 0.2; done; sleep 5"),
            SIZE,
        );
        term.expect("tick1", 10 * SECOND);
        term.quiet(Duration::from_millis(600), 10 * SECOND);
        assert!(term.screen().contains("tick5"), "{}", term.screen());
    }

    /// A wait for quiet on a program that never stops printing fails at its limit.
    #[test]
    #[cfg_attr(
        not(feature = "pty-unix"),
        ignore = "needs a pseudo-terminal: the ctxloom crate's `pty-unix` feature"
    )]
    fn quiet_that_never_comes_panics_with_the_screen() {
        if !here() {
            return;
        }
        let term = Term::start(&sh("while :; do echo busy; sleep 0.05; done"), SIZE);
        term.expect("busy", 10 * SECOND);
        let failed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            term.quiet(SECOND, Duration::from_millis(500));
        }));
        assert!(failed.is_err());
    }

    /// The session log holds output and keys on one clock in order, the keys in the order sent after the question, and every output byte exactly as read.
    #[test]
    #[cfg_attr(
        not(feature = "pty-unix"),
        ignore = "needs a pseudo-terminal: the ctxloom crate's `pty-unix` feature"
    )]
    fn the_session_logs_output_and_keys_in_order_on_one_clock() {
        if !here() {
            return;
        }
        let mut term = Term::start(
            &sh("printf 'name? '; read name; echo \"hi $name\"; sleep 5"),
            SIZE,
        );
        term.expect("name?", 10 * SECOND);
        term.send("alice");
        term.enter();
        term.expect("hi alice", 10 * SECOND);
        // The program is still printing (its line's end may come at any moment), so the log is read between two readings of
        // the output: it holds at least the first and at most the second.
        let before = term.raw();
        let (_, log) = term.session();
        let after = term.raw();
        let times: Vec<Duration> = log.iter().map(|(at, _)| *at).collect();
        assert!(times.windows(2).all(|w| w[0] <= w[1]), "{log:?}");
        let typed = log
            .iter()
            .position(|(_, io)| *io == Io::Input("alice".into()))
            .expect("the keys are logged");
        // The tty echoes "alice" as it arrives, so its echo may be logged
        // before or after the Enter: only the keys' own order is fixed.
        let next_key = log[typed + 1..]
            .iter()
            .find(|(_, io)| matches!(io, Io::Input(_)))
            .map(|(_, io)| io);
        assert_eq!(next_key, Some(&Io::Input("\r".into())), "{log:?}");
        let asked = log
            .iter()
            .position(|(_, io)| matches!(io, Io::Output(b) if String::from_utf8_lossy(b).contains("name?")))
            .expect("the question is logged");
        assert!(asked < typed, "{log:?}");
        let printed: Vec<u8> = log
            .iter()
            .filter_map(|(_, io)| match io {
                Io::Output(bytes) => Some(bytes.clone()),
                Io::Input(_) => None,
            })
            .flatten()
            .collect();
        assert!(
            printed.starts_with(&before) && after.starts_with(&printed),
            "every chunk is logged as read: {before:?}, {printed:?}, {after:?}"
        );
        assert_eq!(term.size(), SIZE);
    }

    /// The exit code reported is the program's own.
    #[test]
    #[cfg_attr(
        not(feature = "pty-unix"),
        ignore = "needs a pseudo-terminal: the ctxloom crate's `pty-unix` feature"
    )]
    fn the_programs_exit_code_is_its_own() {
        if !here() {
            return;
        }
        let mut term = Term::start(&sh("exit 7"), SIZE);
        assert_eq!(term.exit(10 * SECOND), Some(7));
    }

    /// A secret drawn on screen in pieces, never whole in the raw bytes, is still caught as leaked and kept out of the dump.
    #[test]
    #[cfg_attr(
        not(feature = "pty-unix"),
        ignore = "needs a pseudo-terminal: the ctxloom crate's `pty-unix` feature"
    )]
    fn a_secret_assembled_on_the_screen_is_caught_and_never_dumped() {
        if !here() {
            return;
        }
        // Drawn in two halves, the second first: no run of the raw bytes
        // holds it whole.
        let term = Term::start(
            &sh("sleep 0.5; printf '\\033[1;7Hcret-value'; printf '\\033[1;1Hthe-se'; sleep 5"),
            SIZE,
        );
        term.secrets(&["the-secret-value".to_string()]);
        term.expect("cret-value", 10 * SECOND);
        term.quiet(Duration::from_millis(300), 10 * SECOND);
        assert!(
            !String::from_utf8_lossy(&term.raw()).contains("the-secret-value"),
            "the raw bytes never hold it whole"
        );
        assert!(term.leaked());
        assert!(!term.dump("x").contains("the-secret-value"));
    }

    /// A screen that never shows a declared secret is not reported as leaked.
    #[test]
    #[cfg_attr(
        not(feature = "pty-unix"),
        ignore = "needs a pseudo-terminal: the ctxloom crate's `pty-unix` feature"
    )]
    fn a_screen_without_a_secret_has_not_leaked() {
        if !here() {
            return;
        }
        let term = Term::start(&sh("echo nothing to hide; sleep 5"), SIZE);
        term.secrets(&["the-secret-value".to_string()]);
        term.expect("nothing to hide", 10 * SECOND);
        assert!(!term.leaked());
    }
}
