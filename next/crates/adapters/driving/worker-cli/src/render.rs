//! What the commands print: text for a person, and with `--json` one object for each entry with the same names (the proposal of
//! what the commands print; every form is `[inferred]`). Everything an agent wrote goes through [`plain`] first.
//!
//! A time of day is `HH:MM` in UTC `[inferred]`: no time zone database is read, and the test home has none.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use door_proto::person::v1 as wire;
use prost_types::Timestamp;
use serde_json::{json, Value};

use crate::plain;

pub(crate) fn time_of(stamp: &Timestamp) -> SystemTime {
    let seconds = u64::try_from(stamp.seconds).unwrap_or(0);
    UNIX_EPOCH + Duration::new(seconds, u32::try_from(stamp.nanos).unwrap_or(0))
}

fn seconds_of(stamp: &Timestamp) -> i64 {
    stamp.seconds
}

/// The machine's time zone, read once by the program and handed in: what a time of day is for the person.
pub trait Zone: Send + Sync {
    /// The seconds that the zone is ahead of UTC at the moment `unix_seconds`.
    fn offset_seconds(&self, unix_seconds: i64) -> i32;
}

/// A zone that is always the same distance from UTC: UTC itself (0), and what a test gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FixedZone(pub i32);

impl Zone for FixedZone {
    fn offset_seconds(&self, _: i64) -> i32 {
        self.0
    }
}

/// `HH:MM` in the person's zone.
pub fn clock(stamp: &Timestamp, zone: &dyn Zone) -> String {
    let local = stamp.seconds + i64::from(zone.offset_seconds(stamp.seconds));
    let day = local.rem_euclid(86_400);
    format!("{:02}:{:02}", day / 3600, day % 3600 / 60)
}

/// `2026-12-26T18:42:00+00:00`: JSON stays in UTC, with its offset.
pub fn rfc3339(stamp: &Timestamp) -> String {
    let days = stamp.seconds.div_euclid(86_400);
    let day = stamp.seconds.rem_euclid(86_400);
    // The civil date of a day count (days from 1970-01-01), by the days-from-civil algorithm run backwards.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z.rem_euclid(146_097);
    let year_of_era = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * of_year + 2) / 153;
    let date = of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{date:02}T{:02}:{:02}:{:02}+00:00",
        day / 3600,
        day % 3600 / 60,
        day % 60
    )
}

/// How long ago: `<1 min`, `4 min`, `3 h`, `2 d`.
pub fn age(since: &Timestamp, now: SystemTime) -> String {
    let elapsed = now
        .duration_since(time_of(since))
        .unwrap_or_default()
        .as_secs();
    match elapsed {
        0..=59 => "<1 min".to_owned(),
        60..=3599 => format!("{} min", elapsed / 60),
        3600..=172_799 => format!("{} h", elapsed / 3600),
        _ => format!("{} d", elapsed / 86_400),
    }
}

fn kind_of(state: &wire::State) -> wire::StateKind {
    wire::StateKind::try_from(state.kind).unwrap_or(wire::StateKind::Unspecified)
}

/// The stable name of a state, for `--json`'s `state_kind`.
pub fn state_kind(state: &wire::State) -> &'static str {
    use wire::StateKind as K;
    match kind_of(state) {
        K::Unspecified => "unknown",
        K::StateStarting => "starting",
        K::StateWorking => "working",
        K::StateIdle => "idle",
        K::StateWaitsForYou => "waits-for-you",
        K::StateStartsAgain => "starts-again",
        K::StateUsageLimit => "usage-limit",
        K::StateStopping => "stopping",
        K::StateStopped => "stopped",
        K::StateGivenUp => "given-up",
        K::StateNotReachable => "not-reachable",
    }
}

/// The state in words, without how long it has lasted: the same words each time it is asked, so that what reads them can compare.
pub fn state_words(state: &wire::State, zone: &dyn Zone) -> String {
    use wire::StateKind as K;
    match kind_of(state) {
        K::Unspecified => "unknown".to_owned(),
        K::StateStarting => "starting".to_owned(),
        K::StateWorking => "working".to_owned(),
        K::StateIdle => "idle".to_owned(),
        K::StateWaitsForYou => "waits for you".to_owned(),
        K::StateStartsAgain => {
            let at = state
                .at
                .as_ref()
                .map(|t| clock(t, zone))
                .unwrap_or_default();
            format!("starts again at {at} ({})", state.tries)
        }
        K::StateUsageLimit => match &state.until {
            Some(until) => format!("usage limit until {}", clock(until, zone)),
            None => "usage limit".to_owned(),
        },
        K::StateStopping => "stopping".to_owned(),
        K::StateStopped => "stopped".to_owned(),
        K::StateGivenUp => "given up".to_owned(),
        K::StateNotReachable => "not reachable".to_owned(),
    }
}

/// The state as a list shows it: the words, and how long a state that lasts has lasted.
pub fn state_text(state: &wire::State, now: SystemTime, zone: &dyn Zone) -> String {
    use wire::StateKind as K;
    let words = state_words(state, zone);
    // [inferred] A limit whose time has gone by is not coming: the command knows the time when it prints, the list does not.
    if let (K::StateUsageLimit, Some(until)) = (kind_of(state), &state.until) {
        let passed = u64::try_from(until.seconds).is_ok_and(|s| {
            now.duration_since(std::time::UNIX_EPOCH)
                .is_ok_and(|n| n.as_secs() >= s)
        });
        if passed {
            return format!("usage limit, was to lift at {}", clock(until, zone));
        }
    }
    match (kind_of(state), &state.since) {
        (K::StateWorking | K::StateIdle | K::StateWaitsForYou, Some(since)) => {
            format!("{words}, {}", age(since, now))
        }
        _ => words,
    }
}

/// How a run ended, in one of the words of the proposal.
pub fn end_words(end: &wire::End) -> String {
    use wire::EndKind as K;
    match wire::EndKind::try_from(end.kind).unwrap_or(K::Unspecified) {
        K::Unspecified => "unknown".to_owned(),
        K::EndRunning => "working".to_owned(),
        K::EndExited => format!("exited (code {})", end.code),
        K::EndCrashedSignal => format!("crashed: killed by signal {}", end.signal),
        K::EndCrashedExit => format!("crashed: exit code {} in a turn", end.code),
        K::EndStoppedBy => format!(
            "stopped by {}",
            if end.who.is_empty() { "you" } else { &end.who }
        ),
        K::EndCouldNotStart => format!("could not start: {}", end.detail),
        K::EndUsageLimit => "usage limit".to_owned(),
        K::EndCleared => "cleared".to_owned(),
        K::EndUpgrade => "ended for an upgrade".to_owned(),
        K::EndRunnerLost => "its runner was lost".to_owned(),
    }
}

pub fn kind_words(kind: i32) -> &'static str {
    use wire::EntryKind as K;
    match K::try_from(kind).unwrap_or(K::Unspecified) {
        K::Unspecified => "unknown",
        K::EntryPermission => "permission",
        K::EntryQuestion => "question",
        K::EntryRequest => "request",
        K::EntryAgreement => "agreement",
        K::EntryMayBeLost => "may be lost",
        K::EntryGivenUp => "given up",
        K::EntryNotice => "notice",
    }
}

fn or_dash(text: &str) -> String {
    if text.is_empty() {
        "-".to_owned()
    } else {
        plain::line(text)
    }
}

fn nothing_if_empty(text: &str) -> Value {
    if text.is_empty() {
        Value::Null
    } else {
        Value::String(plain::line(text))
    }
}

/// Columns, each as wide as its widest cell and two more; the last one as it is.
pub fn table(header: &[&str], rows: &[Vec<String>]) -> String {
    let mut widths: Vec<usize> = header.iter().map(|h| h.chars().count()).collect();
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            widths[i] = widths[i].max(cell.chars().count());
        }
    }
    let mut out = String::new();
    let mut line = |cells: Vec<&str>| {
        let last = cells.len() - 1;
        let mut text = String::new();
        for (i, cell) in cells.iter().enumerate() {
            text.push_str(cell);
            if i < last {
                let pad = widths[i] + 2 - cell.chars().count();
                text.extend(std::iter::repeat_n(' ', pad));
            }
        }
        out.push_str(text.trim_end());
        out.push('\n');
    };
    line(header.to_vec());
    for row in rows {
        line(row.iter().map(String::as_str).collect());
    }
    out
}

// --- workers ------------------------------------------------------------------------------------------------------------------

fn state_of(row: &wire::WorkerRow) -> wire::State {
    row.state.unwrap_or_default()
}

pub fn worker_row_json(row: &wire::WorkerRow, zone: &dyn Zone) -> Value {
    let state = state_of(row);
    json!({
        "name": row.name,
        "role": row.role,
        "state": state_words(&state, zone),
        "state_kind": state_kind(&state),
        "since": state.since.as_ref().map(seconds_of),
        "at": state.at.as_ref().map(seconds_of),
        "until": state.until.as_ref().map(seconds_of),
        "tries": state.tries,
        "orchestrator": nothing_if_empty(&row.orchestrator),
        "title": nothing_if_empty(&row.title),
    })
}

pub fn worker_list(
    rows: &[wire::WorkerRow],
    now: SystemTime,
    zone: &dyn Zone,
    json: bool,
) -> String {
    if json {
        return pretty(&Value::Array(
            rows.iter().map(|r| worker_row_json(r, zone)).collect(),
        ));
    }
    if rows.is_empty() {
        return "no workers\n".to_owned();
    }
    let cells: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            vec![
                plain::line(&r.name),
                plain::line(&r.role),
                state_text(&state_of(r), now, zone),
                or_dash(&r.orchestrator),
                or_dash(&r.title),
            ]
        })
        .collect();
    table(&["NAME", "ROLE", "STATE", "ORCHESTRATOR", "TITLE"], &cells)
}

pub fn worker_show(
    shown: &wire::show_worker_answer::Shown,
    now: SystemTime,
    zone: &dyn Zone,
    json: bool,
) -> String {
    let default = wire::WorkerRow::default();
    let row = shown.row.as_ref().unwrap_or(&default);
    if json {
        let mut value = worker_row_json(row, zone);
        let runs: Vec<Value> = shown
            .runs
            .iter()
            .map(|r| {
                json!({
                    "number": r.number,
                    "since": r.since.as_ref().map(rfc3339),
                    "since_at": r.since.as_ref().map(seconds_of),
                    "until": r.until.as_ref().map(rfc3339),
                    "until_at": r.until.as_ref().map(seconds_of),
                    "how": plain::line(&end_words(&r.end.clone().unwrap_or_default())),
                })
            })
            .collect();
        let object = value.as_object_mut().expect("a row is an object");
        object.insert("folder".into(), json!(plain::line(&shown.folder)));
        object.insert("branch".into(), json!(plain::line(&shown.branch)));
        object.insert("program".into(), json!(plain::line(&shown.program)));
        object.insert("model".into(), json!(plain::line(&shown.model)));
        object.insert(
            "children".into(),
            json!(shown
                .children
                .iter()
                .map(|c| plain::line(c))
                .collect::<Vec<_>>()),
        );
        object.insert("runs".into(), Value::Array(runs));
        return pretty(&value);
    }
    let state = state_of(row);
    let mut out = format!("{}  ({})\n", plain::line(&row.name), plain::line(&row.role));
    let mut field = |name: &str, value: String| out.push_str(&format!("  {name:<13}{value}\n"));
    field("state", state_text(&state, now, zone));
    field("title", or_dash(&row.title));
    field("orchestrator", or_dash(&row.orchestrator));
    if !shown.children.is_empty() {
        let children: Vec<String> = shown.children.iter().map(|c| plain::line(c)).collect();
        field("children", children.join(", "));
    }
    field("folder", or_dash(&shown.folder));
    field("branch", or_dash(&shown.branch));
    field(
        "program",
        format!(
            "{}, model {}",
            or_dash(&shown.program),
            or_dash(&shown.model)
        ),
    );
    out.push_str("runs\n");
    for run in &shown.runs {
        let since = run
            .since
            .as_ref()
            .map(|t| clock(t, zone))
            .unwrap_or_default();
        let span = match &run.until {
            Some(until) => format!("{since} to {}", clock(until, zone)),
            None => format!("since {since}"),
        };
        let how = end_words(&run.end.clone().unwrap_or_default());
        out.push_str(&format!(
            "  {}  {span:<22}{}\n",
            run.number,
            plain::line(&how)
        ));
    }
    out
}

/// The words that tell the person that the transcript is not whole (`behind`): the running agent's record is in an older form.
pub const BEHIND: &str = "the newest turns of the running agent are told later: its record is in an older form, which is not changed while it runs";

/// The turns, and in the JSON `{"turns": [...], "behind": bool}`: `behind` says that the running agent's newest turns are not in them, so
/// that a program that reads it does not take the transcript for whole. In the words, a line says so, only when it is so.
pub fn transcript(turns: &[wire::Turn], behind: bool, json: bool) -> String {
    use wire::TurnHow as H;
    let how = |turn: &wire::Turn| match wire::TurnHow::try_from(turn.how).unwrap_or(H::Unspecified)
    {
        H::TurnAnswered => "answered",
        H::TurnFailed => "failed",
        H::TurnCut => "cut",
        H::TurnLimit => "usage limit",
        H::Unspecified => "unknown",
    };
    let from = |m: &wire::TurnMessage| {
        if m.from.is_empty() {
            "you".to_owned()
        } else {
            plain::line(&m.from)
        }
    };
    let way = |m: &wire::TurnMessage| match door_proto::agent::v1::Way::try_from(m.way)
        .unwrap_or_default()
    {
        door_proto::agent::v1::Way::Steer => "steer",
        door_proto::agent::v1::Way::Urgent => "urgent",
        door_proto::agent::v1::Way::Interrupt => "interrupt",
        _ => "wake",
    };
    if json {
        let all: Vec<Value> = turns
            .iter()
            .enumerate()
            .map(|(n, t)| {
                json!({
                    "number": n + 1,
                    "how": how(t),
                    "cut": t.cut,
                    "text": t.text,
                    "messages": t.messages.iter().map(|m| json!({
                        "id": m.id, "from": from(m), "way": way(m), "again": m.again, "text": m.text,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        return pretty(&json!({"turns": all, "behind": behind}));
    }
    let mut out = String::new();
    if turns.is_empty() {
        out.push_str("no finished turns\n");
    }
    for (n, turn) in turns.iter().enumerate() {
        out.push_str(&format!("turn {} ({})\n", n + 1, how(turn)));
        for m in &turn.messages {
            let again = if m.again { ", given again" } else { "" };
            out.push_str(&format!(
                "  {} -> {} ({}{again}): {}\n",
                from(m),
                plain::line(&m.id),
                way(m),
                plain::block(&m.text)
            ));
        }
        out.push_str(&format!("  answer: {}\n", plain::block(&turn.text)));
        if turn.cut {
            out.push_str(
                "  this turn is cut in the worker's copy: what came after the cut is not here\n",
            );
        }
    }
    if behind {
        out.push_str(BEHIND);
        out.push('\n');
    }
    out
}

// --- the inbox ----------------------------------------------------------------------------------------------------------------

/// How much of what an entry is about a list shows: an agent wrote it, and a line that runs on hides what the person must read. What
/// is left out says so, and `inbox show` has the whole of it.
pub const WHAT_SHOWN: usize = 200;

pub fn entry_json(entry: &wire::Entry) -> Value {
    json!({
        "name": entry.name,
        "kind": kind_words(entry.kind),
        "from": plain::line(&entry.from),
        "until": entry.until.as_ref().map(rfc3339),
        "what": plain::cut(&plain::line(&entry.what), WHAT_SHOWN),
        "how": (!entry.how.is_empty()).then(|| plain::line(&entry.how)),
    })
}

pub fn inbox_list(entries: &[wire::Entry], zone: &dyn Zone, json: bool) -> String {
    if json {
        return pretty(&Value::Array(entries.iter().map(entry_json).collect()));
    }
    if entries.is_empty() {
        return "the inbox is empty\n".to_owned();
    }
    // What has ended is told how, in a column that is there only when something in the list has ended.
    let ended = entries.iter().any(|e| !e.how.is_empty());
    let cells: Vec<Vec<String>> = entries
        .iter()
        .map(|e| {
            let mut row = vec![
                plain::line(&e.name),
                kind_words(e.kind).to_owned(),
                plain::line(&e.from),
                e.until
                    .as_ref()
                    .map_or_else(|| "-".to_owned(), |t| clock(t, zone)),
            ];
            if ended {
                row.push(if e.how.is_empty() {
                    "open".to_owned()
                } else {
                    plain::line(&e.how)
                });
            }
            row.push(plain::cut(&plain::line(&e.what), WHAT_SHOWN));
            row
        })
        .collect();
    if ended {
        return table(&["NAME", "KIND", "FROM", "UNTIL", "HOW", "WHAT"], &cells);
    }
    table(&["NAME", "KIND", "FROM", "UNTIL", "WHAT"], &cells)
}

pub fn inbox_show(shown: &wire::show_entry_answer::Shown, zone: &dyn Zone, json: bool) -> String {
    let default = wire::Entry::default();
    let entry = shown.entry.as_ref().unwrap_or(&default);
    if json {
        let mut value = entry_json(entry);
        let object = value.as_object_mut().expect("an entry is an object");
        object.insert("detail".into(), json!(shown.detail));
        object.insert("options".into(), json!(shown.options));
        return pretty(&value);
    }
    let mut out = format!(
        "{}  ({} from {})\n",
        plain::line(&entry.name),
        kind_words(entry.kind),
        plain::line(&entry.from)
    );
    if let Some(until) = &entry.until {
        out.push_str(&format!("  until {}\n", clock(until, zone)));
    }
    out.push_str(&format!(
        "  {}\n\n{}\n",
        plain::cut(&plain::line(&entry.what), WHAT_SHOWN),
        plain::block(&shown.detail)
    ));
    if !shown.options.is_empty() {
        out.push_str("options\n");
        for option in &shown.options {
            out.push_str(&format!("  {}\n", plain::line(option)));
        }
    }
    out
}

// --- settings --------------------------------------------------------------------------------------------------------------------

pub fn settings(settings: &[wire::Setting], json: bool) -> String {
    let cells: Vec<Vec<String>> = settings
        .iter()
        .map(|s| {
            let value = match &s.value {
                Some(wire::setting::Value::Time(t)) => duration_text::format_exact(Duration::new(
                    u64::try_from(t.seconds).unwrap_or(0),
                    u32::try_from(t.nanos).unwrap_or(0),
                )),
                Some(wire::setting::Value::Flag(true)) => "on".to_owned(),
                Some(wire::setting::Value::Flag(false)) => "off".to_owned(),
                Some(wire::setting::Value::List(list)) => list.items.join(", "),
                Some(wire::setting::Value::Bytes(n)) => format!("{n} bytes"),
                Some(wire::setting::Value::Text(t)) if t.is_empty() => "none".to_owned(),
                Some(wire::setting::Value::Text(t)) => plain::line(t),
                None => "-".to_owned(),
            };
            let source = if s.file.is_empty() {
                "default"
            } else {
                &s.file
            };
            vec![s.name.clone(), value, plain::line(source)]
        })
        .collect();
    if json {
        let all: Vec<Value> = cells
            .iter()
            .map(|c| json!({"name": c[0], "value": c[1], "source": c[2]}))
            .collect();
        return pretty(&Value::Array(all));
    }
    // No header: a line is `name  value  source`.
    let mut width = [0usize; 2];
    for c in &cells {
        width[0] = width[0].max(c[0].len());
        width[1] = width[1].max(c[1].len());
    }
    let mut out = String::new();
    for c in &cells {
        out.push_str(&format!(
            "{:<w0$}  {:<w1$}  {}\n",
            c[0],
            c[1],
            c[2],
            w0 = width[0],
            w1 = width[1]
        ));
    }
    out
}

pub fn pretty(value: &Value) -> String {
    let mut text = serde_json::to_string_pretty(value).expect("a value is text");
    text.push('\n');
    text
}

#[cfg(test)]
#[path = "render.test.rs"]
mod tests;

/// What a watcher is shown of a piece: its text made safe for a terminal, or in `--format json` one object to a line. Each piece is made
/// safe by itself, so that a sequence that was cut between two pieces is cut in both: no control character is left to join them.
pub fn watched_piece(text: &str, json: bool) -> String {
    if json {
        return format!("{}\n", json!({ "piece": text }));
    }
    plain::block(text)
}

/// What is shown when a turn ends. Its text is shown only when it was not shown as pieces; a line is ended first if a piece left it open.
pub fn watched_turn(turn: &wire::WatchedTurn, at_line_start: bool, json: bool) -> String {
    use wire::TurnHow as H;
    let how = match wire::TurnHow::try_from(turn.how).unwrap_or(H::Unspecified) {
        H::TurnAnswered => "answered",
        H::TurnFailed => "failed",
        H::TurnCut => "cut",
        H::TurnLimit => "usage limit",
        H::Unspecified => "unknown",
    };
    if json {
        let text = if turn.shown { "" } else { turn.text.as_str() };
        return format!(
            "{}\n",
            json!({ "turn": { "how": how, "shown": turn.shown, "text": text } })
        );
    }
    let mut out = String::new();
    if !at_line_start {
        out.push('\n');
    }
    if !turn.shown {
        out.push_str(&plain::block(&turn.text));
        if !turn.text.ends_with('\n') {
            out.push('\n');
        }
    }
    out
}

/// What is shown when the worker is closed.
pub fn watched_closed(at_line_start: bool, json: bool) -> String {
    if json {
        return format!("{}\n", json!({ "closed": true }));
    }
    if at_line_start {
        String::new()
    } else {
        "\n".to_owned()
    }
}

/// What is shown where a part of a turn could not be made up: that it was left out, and where it is.
pub fn watched_left(worker: &str, at_line_start: bool, json: bool) -> String {
    if json {
        return format!("{}\n", json!({ "left": true }));
    }
    format!(
        "{}[a part of this turn is not shown here: \"ctxloom worker transcript show {}\" has it]\n",
        if at_line_start { "" } else { "\n" },
        plain::line(worker)
    )
}
