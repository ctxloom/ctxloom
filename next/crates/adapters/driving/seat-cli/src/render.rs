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

/// `HH:MM`, UTC.
pub fn clock(stamp: &Timestamp) -> String {
    let day = stamp.seconds.rem_euclid(86_400);
    format!("{:02}:{:02}", day / 3600, day % 3600 / 60)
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
pub fn state_words(state: &wire::State) -> String {
    use wire::StateKind as K;
    match kind_of(state) {
        K::Unspecified => "unknown".to_owned(),
        K::StateStarting => "starting".to_owned(),
        K::StateWorking => "working".to_owned(),
        K::StateIdle => "idle".to_owned(),
        K::StateWaitsForYou => "waits for you".to_owned(),
        K::StateStartsAgain => {
            let at = state.at.as_ref().map(clock).unwrap_or_default();
            format!("starts again at {at} ({})", state.tries)
        }
        K::StateUsageLimit => match &state.until {
            Some(until) => format!("usage limit until {}", clock(until)),
            None => "usage limit".to_owned(),
        },
        K::StateStopping => "stopping".to_owned(),
        K::StateStopped => "stopped".to_owned(),
        K::StateGivenUp => "given up".to_owned(),
        K::StateNotReachable => "not reachable".to_owned(),
    }
}

/// The state as a list shows it: the words, and how long a state that lasts has lasted.
pub fn state_text(state: &wire::State, now: SystemTime) -> String {
    use wire::StateKind as K;
    let words = state_words(state);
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

// --- seats ------------------------------------------------------------------------------------------------------------------

fn state_of(row: &wire::SeatRow) -> wire::State {
    row.state.clone().unwrap_or_default()
}

pub fn seat_row_json(row: &wire::SeatRow) -> Value {
    let state = state_of(row);
    json!({
        "name": row.name,
        "role": row.role,
        "state": state_words(&state),
        "state_kind": state_kind(&state),
        "since": state.since.as_ref().map(seconds_of),
        "at": state.at.as_ref().map(seconds_of),
        "until": state.until.as_ref().map(seconds_of),
        "tries": state.tries,
        "orchestrator": nothing_if_empty(&row.orchestrator),
        "title": nothing_if_empty(&row.title),
    })
}

pub fn seat_list(rows: &[wire::SeatRow], now: SystemTime, json: bool) -> String {
    if json {
        return pretty(&Value::Array(rows.iter().map(seat_row_json).collect()));
    }
    if rows.is_empty() {
        return "no seats\n".to_owned();
    }
    let cells: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            vec![
                plain::line(&r.name),
                plain::line(&r.role),
                state_text(&state_of(r), now),
                or_dash(&r.orchestrator),
                or_dash(&r.title),
            ]
        })
        .collect();
    table(&["NAME", "ROLE", "STATE", "ORCHESTRATOR", "TITLE"], &cells)
}

pub fn seat_show(shown: &wire::show_seat_answer::Shown, now: SystemTime, json: bool) -> String {
    let default = wire::SeatRow::default();
    let row = shown.row.as_ref().unwrap_or(&default);
    if json {
        let mut value = seat_row_json(row);
        let runs: Vec<Value> = shown
            .runs
            .iter()
            .map(|r| {
                json!({
                    "number": r.number,
                    "since": r.since.as_ref().map(clock),
                    "since_at": r.since.as_ref().map(seconds_of),
                    "until": r.until.as_ref().map(clock),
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
        object.insert("runs".into(), Value::Array(runs));
        return pretty(&value);
    }
    let state = state_of(row);
    let mut out = format!("{}  ({})\n", plain::line(&row.name), plain::line(&row.role));
    let mut field = |name: &str, value: String| out.push_str(&format!("  {name:<13}{value}\n"));
    field("state", state_text(&state, now));
    field("title", or_dash(&row.title));
    field("orchestrator", or_dash(&row.orchestrator));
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
        let since = run.since.as_ref().map(clock).unwrap_or_default();
        let span = match &run.until {
            Some(until) => format!("{since} to {}", clock(until)),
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

pub fn transcript(turns: &[wire::Turn], json: bool) -> String {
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
        return pretty(&Value::Array(all));
    }
    if turns.is_empty() {
        return "no finished turns\n".to_owned();
    }
    let mut out = String::new();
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
                "  this turn is cut in the seat's copy: what came after the cut is not here\n",
            );
        }
    }
    out
}

// --- the inbox ----------------------------------------------------------------------------------------------------------------

pub fn entry_json(entry: &wire::Entry) -> Value {
    json!({
        "name": entry.name,
        "kind": kind_words(entry.kind),
        "from": plain::line(&entry.from),
        "until": entry.until.as_ref().map(clock),
        "what": plain::line(&entry.what),
    })
}

pub fn inbox_list(entries: &[wire::Entry], json: bool) -> String {
    if json {
        return pretty(&Value::Array(entries.iter().map(entry_json).collect()));
    }
    if entries.is_empty() {
        return "the inbox is empty\n".to_owned();
    }
    let cells: Vec<Vec<String>> = entries
        .iter()
        .map(|e| {
            vec![
                plain::line(&e.name),
                kind_words(e.kind).to_owned(),
                plain::line(&e.from),
                e.until.as_ref().map_or_else(|| "-".to_owned(), clock),
                plain::line(&e.what),
            ]
        })
        .collect();
    table(&["NAME", "KIND", "FROM", "UNTIL", "WHAT"], &cells)
}

pub fn inbox_show(shown: &wire::show_entry_answer::Shown, json: bool) -> String {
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
        out.push_str(&format!("  until {}\n", clock(until)));
    }
    out.push_str(&format!(
        "  {}\n\n{}\n",
        plain::line(&entry.what),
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
