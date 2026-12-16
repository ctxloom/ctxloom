//! The steps of the screen rule of `cli/deck_screen*.feature`: `ctxloom deck --format text`
//! on a stood-in terminal (`CTXLOOM_TEST_TERMINAL`) draws each frame as
//! plain lines ended by a line `---` and takes its keys one name a line on
//! stdin. Every step drives the real binary.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use cucumber::{given, then, when};

use super::{daemon_spec, World};
use crate::tests::gherkin_common::split;
use crate::tests::{files, Ran};

/// How long a frame is waited for.
const WAIT: Duration = Duration::from_secs(30);

/// A screen started beside the scenario.
pub(super) struct Screen {
    child: Child,
    keys: ChildStdin,
    frames: Receiver<Vec<String>>,
    /// Every frame read so far, oldest first.
    seen: Vec<Vec<String>>,
    /// The lines of input sent so far: a frame whose `keys: <n>` line says
    /// `n` at least this has been drawn after the loop read them all.
    sent: usize,
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What the screen steps keep.
#[derive(Default)]
pub(super) struct State {
    screen: Option<Screen>,
    pty: Option<Pty>,
}

/// A frame cut into its parts.
struct Parts {
    header: String,
    status: Vec<String>,
    columns: String,
    /// Each row as drawn, its marker first.
    rows: Vec<String>,
    asks_title: String,
    asks: Vec<String>,
    log_title: String,
    log: Vec<String>,
}

/// The input lines the loop had consumed when it drew `frame` (its `keys: <n>`
/// line, which only the text seam draws), none for a frame with no such line.
fn keys_of(frame: &[String]) -> usize {
    frame
        .iter()
        .rev()
        .find_map(|l| l.strip_prefix("keys: "))
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(0)
}

fn parts(frame: &[String]) -> Parts {
    let frame: Vec<String> = frame
        .iter()
        .filter(|l| !l.starts_with("keys: "))
        .cloned()
        .collect();
    let frame = &frame[..];
    let at = |prefix: &str| {
        frame
            .iter()
            .position(|l| l.starts_with(prefix))
            .unwrap_or_else(|| panic!("no {prefix:?} line in {frame:#?}"))
    };
    let columns = frame
        .iter()
        .position(|l| l.trim_start().starts_with("NAME "))
        .unwrap_or_else(|| panic!("no header row in {frame:#?}"));
    HARP_AT.set(frame[columns].trim_start().find("HARP"));
    if let Some(details) = frame.iter().position(|l| l.starts_with("--- details of")) {
        // The details stand where the asks and the log were: their lines are
        // the asks section, and the log has none.
        return Parts {
            header: frame[0].clone(),
            status: frame[1..columns].to_vec(),
            columns: frame[columns].clone(),
            rows: frame[columns + 1..details]
                .iter()
                .filter(|l| !is_project_line(l))
                .cloned()
                .collect(),
            asks_title: frame[details].clone(),
            asks: frame[details + 1..].to_vec(),
            log_title: String::new(),
            log: Vec::new(),
        };
    }
    let asks = at("--- asks of");
    let log = at("--- log of");
    Parts {
        header: frame[0].clone(),
        status: frame[1..columns].to_vec(),
        columns: frame[columns].clone(),
        rows: frame[columns + 1..asks]
            .iter()
            .filter(|l| !is_project_line(l))
            .cloned()
            .collect(),
        asks_title: frame[asks].clone(),
        asks: frame[asks + 1..log].to_vec(),
        log_title: frame[log].clone(),
        log: frame[log + 1..].to_vec(),
    }
}

/// A project line (`  [api]`): between the rows, under `--all`, and no row.
fn is_project_line(line: &str) -> bool {
    line.starts_with("  [") && line.ends_with(']')
}

/// A row's name cell, its indent kept, and its other cells.
fn name_of(row: &str) -> String {
    let body = &row[2..];
    let indent = body.len() - body.trim_start().len();
    let word = body.split_whitespace().next().unwrap_or_default();
    format!("{}{word}", " ".repeat(indent))
}

thread_local! {
    /// Where the HARP column starts in the frame last parsed on this thread:
    /// a row whose label is not its harp says the harp there.
    static HARP_AT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
}

fn harp_of(row: &str) -> String {
    let said = HARP_AT
        .get()
        .and_then(|at| row.get(2 + at..))
        .map(str::trim);
    match said {
        Some(harp) if !harp.is_empty() => harp.to_string(),
        _ => name_of(row).trim().to_string(),
    }
}

fn marked(parts: &Parts) -> Vec<String> {
    parts
        .rows
        .iter()
        .filter(|row| row.starts_with("> "))
        .map(|row| harp_of(row))
        .collect()
}

fn has_row(parts: &Parts, harp: &str) -> bool {
    parts.rows.iter().any(|row| harp_of(row) == harp)
}

fn row_of<'a>(parts: &'a Parts, harp: &str) -> &'a str {
    parts
        .rows
        .iter()
        .find(|row| harp_of(row) == harp)
        .unwrap_or_else(|| panic!("no row for {harp}: {:#?}", parts.rows))
}

fn screen(w: &mut World) -> &mut Screen {
    w.deck_screen.screen.as_mut().expect("a screen was started")
}

/// Read the frames that came, without waiting.
fn drain(w: &mut World) {
    let screen = screen(w);
    while let Ok(frame) = screen.frames.try_recv() {
        screen.seen.push(frame);
    }
}

/// Any frame of `screen`, waited for: the screen draws only once it has heard
/// its snapshot, so a frame says it is watching, and an ask made after is
/// news to it (one made before is in its snapshot).
fn opened(screen: &mut Screen, deadline: Instant) -> Result<Parts, Vec<String>> {
    find(screen, false, &|_| true, deadline)
}

/// Wait for the screen the scenario started, if it started one, to open.
pub(super) fn wait_opened(w: &mut World) {
    if w.deck_screen.screen.is_some() {
        let deadline = Instant::now() + WAIT;
        opened(screen(w), deadline).unwrap_or_else(|_| {
            panic!(
                "the screen never opened:\n{}",
                daemon_spec::daemon_log_text(w)
            )
        });
    }
}

/// The first frame, waited for.
fn first(w: &mut World) -> Vec<String> {
    if screen(w).seen.is_empty() {
        let frame = screen(w)
            .frames
            .recv_timeout(WAIT)
            .unwrap_or_else(|_| panic!("no frame came: {}", daemon_spec::daemon_log_text(w)));
        screen(w).seen.push(frame);
    }
    screen(w).seen[0].clone()
}

/// What a terminal too small for the screen shows instead of it.
const TOO_SMALL: &str = "terminal too small (needs 40x10)";

/// The frame's parts, none for the one line of a terminal too small, which
/// holds no table to read.
fn parsed(frame: &[String]) -> Option<Parts> {
    (frame.first().map(String::as_str) != Some(TOO_SMALL)).then(|| parts(frame))
}

/// A frame of `screen` that satisfies `ok`, waiting for more frames until
/// one does: only the newest frame seen when `newest`, else any frame seen
/// or to come. The screen redraws as its timers count, so a frame that
/// carried news (the bell) is followed by plain ones, and a step about
/// "a frame" must look back at what came; a step about the screen as it
/// stands is about the newest. Err: the newest frame, on the deadline.
fn find(
    screen: &mut Screen,
    newest: bool,
    ok: &dyn Fn(&Parts) -> bool,
    deadline: Instant,
) -> Result<Parts, Vec<String>> {
    loop {
        while let Ok(frame) = screen.frames.try_recv() {
            screen.seen.push(frame);
        }
        let mut candidates = screen.seen.iter().rev();
        let found = match newest {
            true => candidates.next().and_then(|f| parsed(f)).filter(|p| ok(p)),
            false => candidates.filter_map(|f| parsed(f)).find(|p| ok(p)),
        };
        if let Some(found) = found {
            return Ok(found);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        match screen.frames.recv_timeout(left) {
            Ok(frame) => screen.seen.push(frame),
            Err(_) => return Err(screen.seen.last().cloned().unwrap_or_default()),
        }
    }
}

fn found_or_panic(w: &mut World, what: &str, newest: bool, ok: &dyn Fn(&Parts) -> bool) -> Parts {
    let deadline = Instant::now() + WAIT;
    find(screen(w), newest, ok, deadline).unwrap_or_else(|last| {
        panic!(
            "no frame {what}: the last was {last:#?}\n{}",
            daemon_spec::daemon_log_text(w)
        )
    })
}

/// The newest frame that satisfies `ok`, waiting for more frames until one
/// does.
fn until(w: &mut World, what: &str, ok: impl Fn(&Parts) -> bool) -> Parts {
    found_or_panic(w, what, true, &ok)
}

/// Any frame, of those seen and those to come, that satisfies `ok`.
fn until_any(w: &mut World, what: &str, ok: impl Fn(&Parts) -> bool) -> Parts {
    found_or_panic(w, what, false, &ok)
}

fn press_key(w: &mut World, key: &str) {
    let screen = screen(w);
    screen.sent += 1;
    writeln!(screen.keys, "{key}")
        .and_then(|()| screen.keys.flush())
        .expect("the screen takes its keys");
}

fn joined(parts: &Parts) -> String {
    [
        vec![parts.header.clone()],
        parts.status.clone(),
        vec![parts.columns.clone()],
        parts.rows.clone(),
        vec![parts.asks_title.clone()],
        parts.asks.clone(),
        vec![parts.log_title.clone()],
        parts.log.clone(),
    ]
    .concat()
    .join("\n")
}

fn squeezed(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The span every ctxloom clock is moved on by under test-support
/// (`CTXLOOM_TEST_CLOCK_OFFSET`), so a timer reads hours with no waiting.
const CLOCK_OFFSET: &str = "CTXLOOM_TEST_CLOCK_OFFSET";

#[given(expr = "the clock is moved on by {string}")]
fn clock_moved_on(w: &mut World, span: String) {
    w.common.set_env(CLOCK_OFFSET, span);
}

#[given(expr = "I start {string} in a terminal and read its frames")]
#[when(expr = "I start {string} in a terminal and read its frames")]
fn started(w: &mut World, line: String) {
    let words = split(&line);
    assert_eq!(words.first().map(String::as_str), Some("ctxloom"), "{line}");
    let args: Vec<&str> = words[1..].iter().map(String::as_str).collect();
    let mut env = daemon_spec::env_of(w);
    env.push(("CTXLOOM_TEST_TERMINAL".to_string(), "1".to_string()));
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let mut child = match w.common.elsewhere.clone() {
        Some(dir) => w.common.project.start_in_with_input(&dir, &env, &args),
        None => {
            daemon_spec::hold_owner_live(w, "amber-quiet-heron");
            w.common.project.start_with_input(&env, &args)
        }
    };
    let stdout = child.stdout.take().expect("stdout is piped");
    let keys = child.stdin.take().expect("stdin is piped");
    let (tx, frames) = channel();
    std::thread::spawn(move || {
        let mut frame = Vec::new();
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if line == "---" {
                if tx.send(std::mem::take(&mut frame)).is_err() {
                    break;
                }
            } else {
                frame.push(line);
            }
        }
    });
    w.deck_screen.screen = Some(Screen {
        child,
        keys,
        frames,
        seen: Vec::new(),
        sent: 0,
    });
}

#[when(expr = "I press {string}")]
fn pressed(w: &mut World, key: String) {
    drain(w);
    press_key(w, &key);
    // An answer, a confirmation or a refusal changes the frame: it is waited
    // for, so what a step asserts or reads on disk is after the key's effect.
    if key.len() == 1 && "123456789yn".contains(key.as_str()) {
        let frame = after_keys(screen(w), WAIT)
            .unwrap_or_else(|_| panic!("the key {key} was never read by the screen"));
        // A confirmed answer says it was made, or why not; a confirmed
        // close or stop says what it came to.
        if key == "y" {
            assert!(
                frame.iter().any(
                    |line| ["answered", "closed", "asked to stop", "no run of it"]
                        .iter()
                        .any(|word| line.contains(word))
                ),
                "the confirmed answer was not made; the screen says:\n{}",
                frame.join("\n")
            );
        }
    }
    if key == "q" {
        let mut screen = w.deck_screen.screen.take().expect("a screen was started");
        let status = screen.child.wait().expect("ctxloom finishes");
        let mut stderr = String::new();
        if let Some(mut pipe) = screen.child.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut pipe, &mut stderr);
        }
        // The command's end is the scenario's last command.
        w.common.ran = Some(Ran {
            code: status.code().unwrap_or(-1),
            stdout: String::new(),
            stderr,
        });
    }
}

/// The first frame drawn after the loop had read every line sent, read from
/// the screen's frames (those drawn before, a timer's among them, are kept in
/// `seen` and passed over). The frame says what it consumed (`keys: <n>`), so
/// nothing here guesses which frame is the key's.
fn after_keys(screen: &mut Screen, wait: Duration) -> Result<Vec<String>, ()> {
    let deadline = Instant::now() + wait;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let frame = screen.frames.recv_timeout(left).map_err(|_| ())?;
        screen.seen.push(frame.clone());
        if keys_of(&frame) >= screen.sent {
            return Ok(frame);
        }
    }
}

#[when(expr = "I press {string} until {string} is marked")]
fn pressed_until(w: &mut World, key: String, harp: String) {
    for _ in 0..20 {
        let frame = until(w, "with a row marked", |p| !marked(p).is_empty());
        let before = marked(&frame);
        if before == [harp.clone()] {
            return;
        }
        press_key(w, &key);
        // The key's effect is the first frame drawn after the loop read it
        // (`keys: <n>`): a frame drawn meanwhile, by a timer or the daemon's
        // news, says nothing of the key. The verdict is first in the message:
        // the failure dump is cut short where it is read.
        let sent = screen(w).sent;
        let Ok(drawn) = after_keys(screen(w), WAIT) else {
            let log = daemon_spec::daemon_log_text(w);
            let frames = screen(w).seen.clone();
            panic!(
                "the key {key} (input line {sent}) was never read by the screen; marked before: {before:?}; the frames: {frames:#?}\n{log}"
            )
        };
        if marked_in(&drawn) == before {
            let log = daemon_spec::daemon_log_text(w);
            let frames = screen(w).seen.clone();
            panic!(
                "the key {key} (input line {sent}) was read and moved no mark off {before:?}; the frame it drew: {drawn:#?}; the frames: {frames:#?}\n{log}"
            )
        }
    }
    panic!("{harp} was never marked");
}

/// The rows a frame marks.
fn marked_in(frame: &[String]) -> Vec<String> {
    marked(&parts(frame))
}

#[when(expr = "I press {string} and type {string}")]
fn pressed_and_typed(w: &mut World, key: String, text: String) {
    press_key(w, &key);
    press_key(w, &text);
    after_keys(screen(w), WAIT).expect("the screen reads what was typed");
}

#[then(expr = "the details section shows {string}")]
fn details_show(w: &mut World, text: String) {
    until(w, "with those details", |p| {
        p.asks_title.starts_with("--- details of") && p.asks.join("\n").contains(&text)
    });
}

#[then(expr = "the details section is closed")]
fn details_closed(w: &mut World) {
    until(w, "without details", |p| {
        !p.asks_title.starts_with("--- details of")
    });
}

#[then(expr = "the row for {string} is labelled {string}")]
fn row_labelled(w: &mut World, harp: String, label: String) {
    until(w, "with that label", |p| {
        has_row(p, &harp) && row_of(p, &harp)[2..].trim_start().starts_with(&label)
    });
}

#[then(expr = "the status says {string}")]
fn status_says(w: &mut World, text: String) {
    until(w, "with that status", |p| {
        p.status.iter().any(|line| line.contains(&text))
    });
}

#[when(expr = "I press {string} and type nothing")]
fn pressed_and_typed_nothing(w: &mut World, key: String) {
    press_key(w, &key);
    press_key(w, "");
    after_keys(screen(w), WAIT).expect("the screen reads what was typed");
}

#[when(expr = "I resize the terminal to {int} columns and {int} rows")]
fn resized(w: &mut World, columns: u16, rows: u16) {
    press_key(w, &format!("resize {columns}x{rows}"));
    after_keys(screen(w), WAIT).expect("the screen reads the resize");
}

#[then(expr = "the screen shows that line alone")]
fn shows_the_small_line_alone(w: &mut World) {
    // The frame the resize step waited for is the newest seen.
    let frame = screen(w).seen.last().cloned().expect("a frame was drawn");
    let lines: Vec<&String> = frame.iter().filter(|l| !l.starts_with("keys: ")).collect();
    assert_eq!(lines, [TOO_SMALL], "{frame:#?}");
}

#[when(expr = "the ask is answered from another terminal with {string}")]
fn answered_elsewhere(w: &mut World, option: String) {
    let frame = until(w, "with a row marked", |p| !marked(p).is_empty());
    let harp = marked(&frame).remove(0);
    let env = daemon_spec::env_of(w);
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let ran = w
        .common
        .project
        .run_with(&env, &["session", "answer", "--session", &harp, &option]);
    assert_eq!(ran.code, 0, "{}", ran.said());
    // The screen is told by the push: it shows the ask settled.
    until(w, "with the ask settled", |p| {
        p.asks.iter().any(|l| l.contains("answered"))
    });
}

#[then("nothing was written outside the frames")]
fn nothing_outside_frames(w: &mut World) {
    let ran = w.common.ran();
    assert!(
        ran.stderr.trim().is_empty(),
        "the screen wrote outside its frames: {:?}",
        ran.stderr
    );
}

#[then(expr = "the first frame's header row is {string}")]
fn header_row(w: &mut World, want: String) {
    let frame = parts(&first(w));
    assert_eq!(squeezed(&frame.columns), squeezed(&want));
}

#[then(expr = "the first frame has a project line ending with {string}")]
fn first_project_line(w: &mut World, end: String) {
    let frame = first(w);
    assert!(
        frame
            .iter()
            .any(|line| is_project_line(line) && line.ends_with(&end) && line.contains("  ")),
        "{frame:#?}"
    );
}

#[then(expr = "the first frame has a row for {string} and a row for {string}")]
fn first_rows(w: &mut World, a: String, b: String) {
    let frame = parts(&first(w));
    assert!(
        has_row(&frame, &a) && has_row(&frame, &b),
        "{:#?}",
        frame.rows
    );
}

#[then(expr = "the first frame has a row for {string} and no line {string}")]
fn first_row_no_line(w: &mut World, harp: String, line: String) {
    let frame = parts(&first(w));
    assert!(has_row(&frame, &harp), "{:#?}", frame.rows);
    assert!(!frame.status.contains(&line), "{:#?}", frame.status);
}

#[then(expr = "the first frame has a row for {string} and the line {string}")]
fn first_row_and_line(w: &mut World, harp: String, line: String) {
    let frame = parts(&first(w));
    assert!(has_row(&frame, &harp), "{:#?}", frame.rows);
    assert!(frame.status.contains(&line), "{:#?}", frame.status);
}

#[then(expr = "the first frame's header says {string}")]
fn first_header_says(w: &mut World, words: String) {
    let frame = parts(&first(w));
    assert!(frame.header.contains(&words), "{:#?}", frame.header);
}

#[then(expr = "a later frame's header does not say {string}")]
fn later_header_not(w: &mut World, words: String) {
    until(w, "whose header lacks that", |p| !p.header.contains(&words));
}

#[then(expr = "the first frame's asks section lists {string} and {string}")]
fn first_asks_list(w: &mut World, tool: String, input: String) {
    let frame = parts(&first(w));
    let text = frame.asks.join("\n");
    assert!(
        text.contains(&tool) && text.contains(&input),
        "{:#?}",
        frame.asks
    );
}

#[then(expr = "a frame has the line {string}")]
fn a_frame_has_line(w: &mut World, line: String) {
    until_any(w, "with that line", |p| p.status.contains(&line));
}

#[then(regex = r#"^that frame's row for "([^"]+)" shows the state "([^"]+)"$"#)]
fn that_frames_row(w: &mut World, harp: String, state: String) {
    until_any(w, "with the bell and that state", |p| {
        p.status.iter().any(|l| l == "bell") && row_has_state(p, &harp, &state)
    });
}

#[then(expr = "exactly one frame has the line {string}")]
fn one_frame_has_line(w: &mut World, line: String) {
    drain(w);
    let count = screen(w)
        .seen
        .iter()
        .filter(|frame| parts(frame).status.contains(&line))
        .count();
    assert_eq!(count, 1, "{:#?}", screen(w).seen);
}

#[then(expr = "the first frame has no row for {string} and none for {string}")]
fn first_no_rows(w: &mut World, a: String, b: String) {
    let frame = parts(&first(w));
    assert!(
        !has_row(&frame, &a) && !has_row(&frame, &b),
        "{:#?}",
        frame.rows
    );
}

#[then(expr = "the first frame has one row, {string}, marked \"> \"")]
fn first_one_row(w: &mut World, harp: String) {
    let frame = parts(&first(w));
    assert_eq!(frame.rows.len(), 1, "{:#?}", frame.rows);
    assert_eq!(marked(&frame), [harp]);
}

#[then(expr = "the first frame has no row, and a line {string}")]
fn first_no_row_and_line(w: &mut World, line: String) {
    let frame = parts(&first(w));
    assert!(frame.rows.is_empty(), "{:#?}", frame.rows);
    assert!(frame.status.contains(&line), "{:#?}", frame.status);
}

#[then(expr = "a later frame has a row for {string} and no line {string}")]
fn later_row_no_line(w: &mut World, harp: String, line: String) {
    until(w, "with the row and no waiting line", |p| {
        has_row(p, &harp) && !p.status.contains(&line)
    });
}

#[then("exactly one row is marked \"> \", the first row until a key moves it")]
fn one_marked(w: &mut World) {
    let frame = parts(&first(w));
    assert_eq!(marked(&frame).len(), 1, "{:#?}", frame.rows);
    assert!(frame.rows[0].starts_with("> "), "{:#?}", frame.rows);
}

#[then(
    "the table comes before the line \"--- asks of <the selected row's harp>\", which comes before the line \"--- log of <the selected row's harp>\""
)]
fn sections_in_order(w: &mut World) {
    let frame = parts(&first(w));
    let harp = marked(&frame).remove(0);
    assert_eq!(frame.asks_title, format!("--- asks of {harp}"));
    assert_eq!(frame.log_title, format!("--- log of {harp}"));
}

#[then("nothing but the table's rows, those two sections and the header is in the frame")]
fn nothing_else(w: &mut World) {
    let frame = parts(&first(w));
    assert!(frame.status.is_empty(), "{:#?}", frame.status);
    for line in frame.asks.iter().chain(&frame.log) {
        assert!(
            line.starts_with("  "),
            "{line:?} is no entry of its section"
        );
    }
}

#[then(expr = "the first frame's rows are, in order, {string}, {string}, {string}")]
fn rows_in_order(w: &mut World, a: String, b: String, c: String) {
    let frame = parts(&first(w));
    let names: Vec<String> = frame.rows.iter().map(|r| name_of(r)).collect();
    assert_eq!(names, [a, b, c]);
}

#[then("the next frame's rows are in the sort's order, none indented")]
fn flat_rows(w: &mut World) {
    let frame = until(w, "sorted flat", |p| !p.header.contains("sort: tree"));
    assert!(
        frame.rows.iter().all(|r| name_of(r) == harp_of(r)),
        "{:#?}",
        frame.rows
    );
}

#[then(regex = r#"^the frame has "(--- asks of [^"]+)" and its asks section holds "([^"]*)"$"#)]
fn asks_section(w: &mut World, title: String, holds: String) {
    until(w, "with that asks section", |p| {
        p.asks_title == title && p.asks.iter().any(|l| l.contains(&holds))
    });
}

#[then(regex = r#"^the frame has "(--- asks of [^"]+)" and its asks section holds no ask$"#)]
fn asks_section_empty(w: &mut World, title: String) {
    // The section holds the selected session's own asks, then the line that
    // opens the deck's other waiting asks: those are not its asks.
    until(w, "with that empty asks section", |p| {
        p.asks_title == title
            && p.asks
                .first()
                .is_none_or(|line| line.starts_with("  other asks waiting"))
    });
}

#[then(regex = r#"^the frame's row for "([^"]+)" shows the state "([^"]+)"$"#)]
fn row_state(w: &mut World, harp: String, state: String) {
    until(w, "with that state", |p| row_has_state(p, &harp, &state));
}

/// Whether `harp`'s row has `state` after its name: `live` is no part of
/// `! ASK`, and a row in the ask state has no state word of the session's.
fn row_has_state(parts: &Parts, harp: &str, state: &str) -> bool {
    let at = parts.columns.trim_start().find("STATE").unwrap_or(0);
    parts.rows.iter().any(|r| {
        harp_of(r) == harp
            && r.get(2 + at..)
                .is_some_and(|rest| rest.trim_start().starts_with(state))
    })
}

#[then(
    regex = r#"^the asks section holds the ask's name, "Bash", "rm -rf build/" and the options "1 allow-once", "2 allow-session", "3 allow-always", "4 deny"$"#
)]
fn asks_listed(w: &mut World) {
    until(w, "with the ask and its options", |p| {
        let text = p.asks.join("\n");
        text.contains("ask-")
            && text.contains("Bash")
            && text.contains("rm -rf build/")
            && [
                "1 allow-once",
                "2 allow-session",
                "3 allow-always",
                "4 deny",
            ]
            .iter()
            .all(|o| text.contains(o))
    });
}

#[then(expr = "a later frame's asks section for {string} says the ask was answered {string}")]
fn asks_answered(w: &mut World, harp: String, option: String) {
    until(w, "with the ask answered", |p| {
        p.asks_title == format!("--- asks of {harp}")
            && p.asks
                .iter()
                .any(|l| l.contains(&format!("answered {option}")))
    });
}

#[then(regex = r#"^the frame shows "([^"]+)" and "([^"]+)" and "([^"]+)"$"#)]
fn frame_shows(w: &mut World, a: String, b: String, c: String) {
    until(w, "showing all three", |p| {
        // A path in a frame is the host's: `\` joins on Windows.
        let text = joined(p).replace('\\', "/");
        [&a, &b, &c].iter().all(|t| text.contains(t.as_str()))
    });
}

#[then(regex = r#"^the frame says the ask was already settled, answered "([^"]*)"$"#)]
fn already_settled(w: &mut World, option: String) {
    until(w, "saying the ask was settled", |p| {
        let text = joined(p);
        text.contains("already settled") && text.contains(&option)
    });
}

#[then("the child's engine was not told to run the tool")]
fn not_told(w: &mut World) {
    daemon_spec::engine_not_told_to_run(w);
}

#[then(expr = "the log section has {string} and then {string}")]
fn log_has_then(w: &mut World, a: String, b: String) {
    until(w, "with that log", |p| {
        let text = p.log.join("\n");
        matches!((text.find(&a), text.find(&b)), (Some(x), Some(y)) if x < y)
    });
}

#[then(expr = "the log section never shows {string}")]
fn log_never_shows(w: &mut World, text: String) {
    until(w, "with a log that holds none of it", |p| {
        !p.log.is_empty() && !p.log.join("\n").contains(&text)
    });
}

#[then(expr = "a later frame's log section ends with {string}")]
fn log_ends_with(w: &mut World, text: String) {
    until(w, "with that log end", |p| {
        p.log.last().is_some_and(|l| l.contains(&text))
    });
}

#[then(expr = "the frame's header names the filter {string}")]
fn header_filter(w: &mut World, filter: String) {
    until(w, "naming the filter", |p| p.header.contains(&filter));
}

#[then(expr = "the frame's header names the sort {string}")]
fn header_sort(w: &mut World, sort: String) {
    until(w, "naming the sort", |p| p.header.contains(&sort));
}

#[then(expr = "the frame has a row for {string} and no row for {string}")]
fn row_and_no_row(w: &mut World, yes: String, no: String) {
    until(w, "with and without", |p| {
        has_row(p, &yes) && !has_row(p, &no)
    });
}

#[then(expr = "the frame has a row for {string} again")]
fn row_again(w: &mut World, harp: String) {
    until(w, "with the row", |p| has_row(p, &harp));
}

#[then(expr = "the row for {string} is above the row for {string}")]
fn above(w: &mut World, upper: String, lower: String) {
    until(w, "with the rows in order", |p| {
        let at = |h: &str| p.rows.iter().position(|r| harp_of(r) == h);
        matches!((at(&upper), at(&lower)), (Some(a), Some(b)) if a < b)
    });
    let _ = row_of;
}

// ------------------------------------------------- the journey's screen

/// Alice's `ctxloom deck`, at her terminal, once her orchestrator's launches
/// are made.
fn alice_opens(w: &mut World) {
    super::deck::launch_pending(w);
    started(w, "ctxloom deck --format text".to_string());
}

#[when("Alice opens `ctxloom deck` at her terminal")]
fn alice_opens_top(w: &mut World) {
    alice_opens(w);
}

#[given("Alice has `ctxloom deck` open at her terminal")]
fn alice_has_top_open(w: &mut World) {
    alice_opens(w);
}

#[given(expr = "Alice has `ctxloom deck` open at her terminal, with {string} selected")]
fn alice_has_top_open_selected(w: &mut World, harp: String) {
    alice_opens(w);
    pressed_until(w, "down".to_string(), harp);
}

#[when(expr = "Alice selects {string}")]
fn alice_selects(w: &mut World, harp: String) {
    pressed_until(w, "down".to_string(), harp);
}

#[given(regex = r#"^the engine of "([^"]+)" has asked to run "([^"]+)" with "([^"]*)"$"#)]
fn engine_has_asked(w: &mut World, child: String, tool: String, input: String) {
    daemon_spec::ask_holding_alarms(w, &child, &tool, &input);
}

#[then(
    regex = r#"^the table's top part has a row for "([^"]+)" with its children "([^"]+)" and "([^"]+)" under it$"#
)]
fn tree_rows(w: &mut World, owner: String, a: String, b: String) {
    let frame = until(w, "with the tree", |p| {
        [&owner, &a, &b].iter().all(|h| has_row(p, h))
    });
    let indent = |harp: &str| name_of(row_of(&frame, harp)).len() - harp.len();
    let at = |harp: &str| frame.rows.iter().position(|r| harp_of(r) == harp);
    for child in [&a, &b] {
        assert!(
            indent(child) > indent(&owner),
            "{child} is not under {owner}"
        );
        assert!(at(child) > at(&owner), "{child} is above {owner}");
    }
}

#[then("each row shows its state and its agent, and its engine and owner are in its details")]
fn rows_show_columns(w: &mut World) {
    let frame = until(w, "with the rows", |p| p.rows.len() >= 3);
    for (harp, agent) in [
        ("amber-quiet-heron", None),
        ("brisk-copper-moth", Some("reviewer")),
        ("quiet-silver-fern", Some("fixer")),
    ] {
        let row = row_of(&frame, harp);
        for want in ["idle"].into_iter().chain(agent) {
            assert!(row.contains(want), "{harp}'s row lacks {want}: {row}");
        }
        assert!(
            !row.contains("claude-code"),
            "{harp}'s row still has the engine: {row}"
        );
    }
    // The selected session's details carry the engine.
    press_key(w, "d");
    until(w, "with the details", |p| {
        p.asks_title.starts_with("--- details of") && p.asks.join("\n").contains("claude-code")
    });
    press_key(w, "esc");
    until(w, "with the details closed", |p| {
        !p.asks_title.starts_with("--- details of")
    });
}

#[then("one row is selected, and the bottom part shows that session's asks and log")]
fn one_selected_with_details(w: &mut World) {
    let frame = until(w, "with a row marked", |p| !marked(p).is_empty());
    let selected = marked(&frame);
    assert_eq!(selected.len(), 1, "{selected:?}");
    assert_eq!(frame.asks_title, format!("--- asks of {}", selected[0]));
    assert_eq!(frame.log_title, format!("--- log of {}", selected[0]));
}

#[then(expr = "the row of {string} shows one ask waiting")]
fn row_shows_one_ask(w: &mut World, harp: String) {
    row_state(w, harp, "! ASK".to_string());
}

#[then(
    expr = "the bottom part lists the ask, what it would run, and the options {string}, {string}, {string} and {string}"
)]
fn bottom_lists_ask(w: &mut World, a: String, b: String, c: String, d: String) {
    until(w, "with the ask and its options", |p| {
        let text = p.asks.join("\n");
        text.contains("ask-")
            && text.contains("Bash")
            && text.contains("rm -rf build/")
            && [&a, &b, &c, &d].iter().all(|o| text.contains(o.as_str()))
    });
}

#[then(
    expr = "her first screen shows the ask settled, answered {string}, and no ask waiting on the row"
)]
fn first_screen_settled(w: &mut World, option: String) {
    until(w, "with the ask settled", |p| {
        p.asks
            .iter()
            .any(|l| l.contains(&format!("answered {option}")))
            && marked(p)
                .first()
                .is_some_and(|harp| !row_of(p, harp).contains("ASK"))
    });
}

#[when(expr = "Alice chooses {string} for the ask on the screen")]
fn alice_chooses(w: &mut World, option: String) {
    // The reading pane's asks take the choice: tab to them, then its number.
    let frame = until(w, "with the ask offered", |p| {
        p.asks.iter().any(|l| l.contains(&format!(" {option}")))
    });
    let number = frame
        .asks
        .iter()
        .flat_map(|l| {
            l.split_whitespace()
                .collect::<Vec<_>>()
                .windows(2)
                .map(|w| (w[0].to_string(), w[1].to_string()))
                .collect::<Vec<_>>()
        })
        .find(|(n, name)| name == &option && n.len() == 1)
        .map(|(n, _)| n)
        .unwrap_or_else(|| panic!("{option} is not numbered: {:#?}", frame.asks));
    pressed(w, "tab".to_string());
    pressed(w, number);
}

#[then(expr = "the bottom part shows the ask settled, answered {string}, by her")]
fn bottom_settled_by_her(w: &mut World, option: String) {
    until(w, "with the ask settled by her", |p| {
        let text = p.asks.join("\n");
        text.contains(&format!("answered {option}"))
    });
}

#[then("the log pane shows what it said, then that its run ended, in that order")]
fn log_said_then_ended(w: &mut World) {
    // An ended session leaves a live view (its default state), so the pane
    // that showed both may be a frame the screen has moved on from: every
    // frame the scenario has seen is looked at, the selected session's.
    let (said, ended) = ("the migration is reversible", "run 1 ended");
    let deadline = Instant::now() + WAIT;
    loop {
        drain(w);
        let shown = |frame: &Vec<String>| {
            let p = parts(frame);
            let text = p.log.join("\n");
            p.log_title == "--- log of quiet-silver-fern"
                && matches!((text.find(said), text.find(ended)), (Some(x), Some(y)) if x < y)
        };
        if screen(w).seen.iter().any(shown) {
            return;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        match screen(w).frames.recv_timeout(left) {
            Ok(frame) => screen(w).seen.push(frame),
            Err(_) => panic!("no frame showed the log in order: {:#?}", screen(w).seen),
        }
    }
}

#[then(expr = "her screen shows the ask expired, and no ask waiting on the row of {string}")]
fn screen_ask_expired(w: &mut World, harp: String) {
    // The reading pane is the selected row's: her screen shows the child's
    // ask where she looks at that child.
    pressed_until(w, "down".to_string(), harp.clone());
    until(w, "with the ask expired", |p| {
        p.asks.iter().any(|l| l.contains("expired")) && !row_of(p, &harp).contains("ASK")
    });
}

#[then("it says it is waiting for a ctxloom daemon, and no ctxloom daemon was started")]
fn says_waiting(w: &mut World) {
    let frame = first(w);
    assert!(
        frame
            .iter()
            .any(|l| l.contains("waiting for a ctxloom daemon")),
        "{frame:#?}"
    );
    daemon_spec::nothing_started(w);
}

#[then(expr = "her screen shows {string} and {string}, and no longer says it is waiting")]
fn screen_shows_both(w: &mut World, a: String, b: String) {
    until(w, "with both rows and no waiting", |p| {
        has_row(p, &a) && has_row(p, &b) && !joined(p).contains("waiting for a ctxloom daemon")
    });
}

// ---------------------------------------------------------------- pty

/// Runs its arguments on a pseudo-terminal of the size asked: the program's
/// output goes to a file as it comes, its stdin is the terminal's keys, and
/// its end, with the terminal's local modes before and after, is a JSON
/// file. (A real pty is the point; nothing here draws.)
const PTY_HELPER: &str = r#"
import fcntl, json, os, pty, select, struct, sys, termios

out, status, cols, rows = sys.argv[1], sys.argv[2], int(sys.argv[3]), int(sys.argv[4])
argv = sys.argv[5:]
pid, fd = pty.fork()
if pid == 0:
    os.execvp(argv[0], argv)


def modes():
    try:
        return termios.tcgetattr(fd)[3]
    except Exception:
        return None


before = modes()
fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
log = open(out, "wb", buffering=0)
keys = True
while True:
    ready, _, _ = select.select([fd] + ([0] if keys else []), [], [], 0.2)
    if fd in ready:
        try:
            data = os.read(fd, 65536)
        except OSError:
            break
        if not data:
            break
        log.write(data)
    if 0 in ready:
        data = os.read(0, 1024)
        if data:
            os.write(fd, data)
        else:
            keys = False
_, state = os.waitpid(pid, 0)
with open(status, "w") as done:
    json.dump({"code": os.waitstatus_to_exitcode(state), "before": before, "after": modes()}, done)
"#;

/// The alternate screen's switches and the cursor's.
const ENTER_ALTERNATE: &str = "\x1b[?1049h";
const LEAVE_ALTERNATE: &str = "\x1b[?1049l";

/// A real terminal's run, beside the scenario.
pub(super) struct Pty {
    child: Child,
    keys: ChildStdin,
    out: std::path::PathBuf,
    status: std::path::PathBuf,
}

impl Drop for Pty {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn shown(pty: &Pty) -> String {
    files::read(&pty.out).unwrap_or_default()
}

#[given("a unix host with a pseudo-terminal")]
fn unix_host(_w: &mut World) {
    if os::host().flavor() != os::Flavor::Unix {
        panic!(
            "{}a pseudo-terminal is a unix device",
            crate::tests::files::UNSUPPORTED
        );
    }
    let ok = std::process::Command::new("python3")
        .args(["-I", "-c", "import pty"])
        .status()
        .is_ok_and(|s| s.success());
    assert!(ok, "python3 with its pty module is needed on PATH");
}

#[when(regex = r#"^I start "([^"]+)" on a pseudo-terminal of (\d+) columns and (\d+) rows$"#)]
fn started_on_pty(w: &mut World, line: String, columns: String, rows: String) {
    let words = split(&line);
    assert_eq!(words.first().map(String::as_str), Some("ctxloom"), "{line}");
    let args: Vec<&str> = words[1..].iter().map(String::as_str).collect();
    let env = daemon_spec::env_of(w);
    let env: Vec<(&str, &str)> = env.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let dir = w.common.project.home().join("pty");
    files::mkdirs(&dir);
    let helper = dir.join("pty-helper.py");
    files::put(&helper, PTY_HELPER);
    let (out, status) = (dir.join("out"), dir.join("status.json"));
    let mut child = w.common.project.start_on_pty(
        &env,
        &args,
        [helper.as_path(), out.as_path(), status.as_path()],
        (&columns, &rows),
    );
    let keys = child.stdin.take().expect("stdin is piped");
    w.deck_screen.pty = Some(Pty {
        child,
        keys,
        out,
        status,
    });
}

#[then(
    regex = r#"^within (\d+) seconds the terminal shows the row "([^"]+)" and the line "([^"]+)"$"#
)]
fn terminal_shows(w: &mut World, seconds: u64, row: String, line: String) {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    loop {
        let pty = w.deck_screen.pty.as_ref().expect("a terminal was started");
        let text = shown(pty);
        if text.contains(&row) && text.contains(&line) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the terminal never showed {row:?} and {line:?}: {text:?}"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[then("the terminal is on its alternate screen")]
fn on_alternate(w: &mut World) {
    let text = shown(w.deck_screen.pty.as_ref().expect("a terminal was started"));
    let entered = text
        .rfind(ENTER_ALTERNATE)
        .expect("it entered the alternate screen");
    assert!(
        text.rfind(LEAVE_ALTERNATE)
            .is_none_or(|left| left < entered),
        "it left it already"
    );
}

#[when(expr = "I type {string} on it")]
fn typed_on_pty(w: &mut World, text: String) {
    let pty = w.deck_screen.pty.as_mut().expect("a terminal was started");
    pty.keys
        .write_all(text.as_bytes())
        .and_then(|()| pty.keys.flush())
        .expect("the terminal takes keys");
    if text == "q" {
        // The command's end is the scenario's last command.
        let done = ended(w);
        w.common.ran = Some(Ran {
            code: done["code"].as_i64().unwrap_or(-1) as i32,
            stdout: String::new(),
            stderr: String::new(),
        });
    }
}

/// The bytes a terminal takes for a key the scenarios name.
fn key_bytes(name: &str) -> &'static str {
    match name {
        "down" => "\x1b[B",
        "up" => "\x1b[A",
        "tab" => "\t",
        "1" => "1",
        "2" => "2",
        "3" => "3",
        "4" => "4",
        "y" => "y",
        "n" => "n",
        other => panic!("no key named {other:?}"),
    }
}

#[when(expr = "I type the keys {string} on it")]
fn typed_keys_on_pty(w: &mut World, names: String) {
    let pty = w.deck_screen.pty.as_mut().expect("a terminal was started");
    for name in names.split_whitespace() {
        pty.keys
            .write_all(key_bytes(name).as_bytes())
            .and_then(|()| pty.keys.flush())
            .expect("the terminal takes keys");
        // A key at a time: the screen answers each before the next.
        std::thread::sleep(Duration::from_millis(400));
    }
}

#[then("the terminal drew nothing but by cursor addressing while the screen was up")]
fn drew_only_by_addressing(w: &mut World) {
    let text = shown(w.deck_screen.pty.as_ref().expect("a terminal was started"));
    let entered = text
        .rfind(ENTER_ALTERNATE)
        .expect("it entered the alternate screen");
    let up = &text[entered..];
    let up = up.find(LEAVE_ALTERNATE).map_or(up, |left| &up[..left]);
    // The screen paints cells at cursor positions; a line break is a line
    // somebody else wrote under it, which lands wherever the cursor is.
    if let Some(at) = up.find(['\n', '\r']) {
        let from = up[..at].char_indices().rev().nth(60).map_or(0, |(i, _)| i);
        panic!(
            "text outside the screen's painting: {:?}",
            &up[from..(at + 80).min(up.len())]
        );
    }
}

/// The run's end: its status file, waited for.
fn ended(w: &mut World) -> serde_json::Value {
    let pty = w.deck_screen.pty.as_mut().expect("a terminal was started");
    let deadline = Instant::now() + WAIT;
    loop {
        if let Ok(text) = files::read(&pty.status) {
            if let Ok(value) = serde_json::from_str(&text) {
                return value;
            }
        }
        assert!(
            Instant::now() < deadline,
            "the run never ended: {:?}",
            shown(pty)
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[then("the terminal is back on its main screen, its modes as they were before")]
fn back_on_main(w: &mut World) {
    let done = ended(w);
    let text = shown(w.deck_screen.pty.as_ref().expect("a terminal was started"));
    let entered = text
        .rfind(ENTER_ALTERNATE)
        .expect("it entered the alternate screen");
    let left = text
        .rfind(LEAVE_ALTERNATE)
        .expect("it left the alternate screen");
    assert!(entered < left, "{text:?}");
    assert!(
        text.rfind("\x1b[?25h").is_some_and(|at| at > entered),
        "the cursor was not shown again"
    );
    // The line discipline's local modes (echo, canonical input) are back,
    // where the kernel still tells them.
    if !done["before"].is_null() && !done["after"].is_null() {
        assert_eq!(done["before"], done["after"], "{done}");
    }
}

/// A screen over a program that reads and ignores its keys, holding `frames`
/// as the frames already drawn.
fn screen_of(frames: Vec<Vec<String>>) -> Screen {
    let mut child = std::process::Command::new("cat")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("cat runs");
    let keys = child.stdin.take().expect("stdin is piped");
    let (tx, rx) = channel();
    for frame in frames {
        tx.send(frame).unwrap();
    }
    Screen {
        child,
        keys,
        frames: rx,
        seen: Vec::new(),
        sent: 0,
    }
}

fn drawn(status: &[&str]) -> Vec<String> {
    let mut frame = vec!["ctxloom deck  scope: this project  filter: none  sort: tree".to_string()];
    frame.extend(status.iter().map(|l| l.to_string()));
    frame.extend(
        [
            "  NAME              STATE AGENT OWNER",
            "> brisk-copper-moth ! ASK 3s",
            "--- asks of brisk-copper-moth",
            "--- log of brisk-copper-moth",
        ]
        .map(String::from),
    );
    frame
}

/// The interleaving that failed a landing: the frame with the bell is drawn,
/// then the timer redraws one more before the step looks.
#[test]
fn test_a_frame_that_had_the_bell_is_found_after_a_later_frame_replaced_it() {
    let mut screen = screen_of(vec![drawn(&["bell"]), drawn(&[])]);
    let soon = Instant::now() + Duration::from_secs(2);
    let has_bell = |p: &Parts| p.status.iter().any(|l| l == "bell");
    assert!(find(&mut screen, false, &has_bell, soon).is_ok());
}

/// The interleaving that failed a landing: a step asked for an ask the moment
/// the screen's process started, before the screen had heard its snapshot.
/// The ask then sat in the snapshot, which is what the person finds, not
/// news, so no frame rang. A screen that has drawn nothing has not opened.
#[test]
fn test_a_screen_that_has_drawn_nothing_has_not_opened() {
    let mut screen = screen_of(vec![]);
    let soon = Instant::now() + Duration::from_millis(300);
    assert!(opened(&mut screen, soon).is_err());
}

/// The deck's screen counts as opened once it has drawn a frame.
#[test]
fn test_a_screen_that_has_drawn_a_frame_has_opened() {
    let mut screen = screen_of(vec![drawn(&[])]);
    let soon = Instant::now() + Duration::from_secs(2);
    assert!(opened(&mut screen, soon).is_ok());
}

/// A search of the screen as it stands looks at the newest frame alone, not at what an older frame showed.
#[test]
fn test_the_screen_as_it_stands_is_its_newest_frame_alone() {
    let mut screen = screen_of(vec![drawn(&["bell"]), drawn(&[])]);
    let soon = Instant::now() + Duration::from_millis(300);
    let has_bell = |p: &Parts| p.status.iter().any(|l| l == "bell");
    assert!(find(&mut screen, true, &has_bell, soon).is_err());
}

/// The interleaving that failed a landing: the screen's own timer draws a frame
/// after the key was sent and before the loop read it. The step must take the
/// frame that has consumed the key, not the first one to come.
#[test]
fn test_a_timer_frame_drawn_before_the_key_is_read_is_not_its_frame() {
    let with = |n: usize, status: &str| -> Vec<String> {
        let mut frame = drawn(&[]);
        frame.push(status.to_string());
        frame.push(format!("keys: {n}"));
        frame
    };
    let mut screen = screen_of(vec![with(0, "timer"), with(1, "answered x")]);
    screen.sent = 1;
    let frame = after_keys(&mut screen, Duration::from_secs(2)).expect("a frame");
    assert!(frame.iter().any(|l| l == "answered x"), "{frame:#?}");
    assert_eq!(screen.seen.len(), 2, "the timer frame is kept as seen");
}
