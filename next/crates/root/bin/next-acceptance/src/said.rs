//! What the commands of ctxloom-next print, and how an agent is given a message: the one module that knows the form, so that a
//! change by the owner is a change here and in no step. Everything is `[inferred]` from the proposal of what the commands print
//! (`.plan/lid/commands.proposal.md`): lists and shows print JSON with `--json`, one object for each entry with the names of the
//! columns; the text is what a person reads, and is read only where the proposal gives it exactly (`config show`, a refusal).
//!
//! A check here says what is wrong in the program's words. A command that printed nothing is "not built", a text or JSON that is
//! not this form is a wrong answer.

use cucumber::codegen::Regex;
use serde_json::Value;

use crate::driver::Ran;
use crate::reasons::{expect, wrong, Check, Failure, Why};
use crate::world::World;

// --- exit codes -------------------------------------------------------------------------------------------------------------

/// A command that is refused or failed.
pub const CODE_REFUSED: i32 = 1;
/// The code of a one-off request whose ask nobody answered.
pub const CODE_UNANSWERED_ASK: i32 = 3;
/// The code of a one-off request that met the provider's usage limit.
pub const CODE_USAGE_LIMIT: i32 = 4;

// --- how an agent is given a message ---------------------------------------------------------------------------------------

/// One message as the agent was given it: `<message id="m1" from="amber-quiet-heron" way="wake" again="true">text</message>`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Given {
    pub id: String,
    /// A worker's name, or `you` for the person; `None` where the text has no tag.
    pub from: Option<String>,
    pub way: String,
    /// Given again after a crash.
    pub again: bool,
    pub body: String,
}

fn tag() -> &'static Regex {
    use std::sync::OnceLock;
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?s)<message ([^>]*)>(.*?)</message>").expect("regex"))
}

fn attribute(attributes: &str, name: &str) -> Option<String> {
    let re = Regex::new(&format!(r#"(?:^|\s){name}="([^"]*)""#)).expect("regex");
    re.captures(attributes)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

/// The messages in a text an agent was given. A text without a tag is one message that says nothing of who sent it.
pub fn given(text: &str) -> Vec<Given> {
    let found: Vec<Given> = tag()
        .captures_iter(text)
        .map(|c| {
            let attributes = c.get(1).map_or("", |m| m.as_str());
            Given {
                id: attribute(attributes, "id").unwrap_or_default(),
                from: attribute(attributes, "from"),
                way: attribute(attributes, "way").unwrap_or_default(),
                again: attribute(attributes, "again").is_some_and(|v| v == "true"),
                body: c.get(2).map_or("", |m| m.as_str()).to_string(),
            }
        })
        .collect();
    if found.is_empty() {
        vec![Given {
            body: text.to_string(),
            ..Given::default()
        }]
    } else {
        found
    }
}

// --- refusals ---------------------------------------------------------------------------------------------------------------

/// The stable code a refusal ends with: `... (worker-in-use)`.
pub fn refusal_code(ran: &Ran) -> Option<String> {
    let re = Regex::new(r"\(([a-z][a-z0-9-]*)\)\s*$").expect("regex");
    ran.stderr
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .and_then(|l| re.captures(l))
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
}

/// The last command was refused: code 1, a stable code at the end of what it said on stderr, and `named` in what it said.
pub fn refused(ran: &Ran, named: &[&str]) -> Check {
    expect(ran.code == Some(CODE_REFUSED), || {
        format!(
            "`{}` ended with {:?}, not with the code for a refusal ({CODE_REFUSED}); it said: {}",
            ran.line,
            ran.code.or(ran.signal),
            ran.said()
        )
    })?;
    expect(refusal_code(ran).is_some(), || {
        format!(
            "the refusal of `{}` ends with no stable code in brackets: {}",
            ran.line, ran.stderr
        )
    })?;
    for name in named {
        expect(ran.said().contains(name), || {
            format!("the refusal does not name {name:?}: {}", ran.said())
        })?;
    }
    Ok(())
}

// --- config show ------------------------------------------------------------------------------------------------------------

/// The name that `config show` gives each time, by the words of a scenario.
pub const SETTING_NAMES: [(&str, &str); 5] = [
    (
        "the time that an ask waits for an answer",
        worker_config::ASK_WAIT,
    ),
    (
        "the time after which a child that keeps crashing is given up",
        worker_config::GIVE_UP_AFTER,
    ),
    (
        "the longest wait before a new start",
        worker_config::LONGEST_WAIT,
    ),
    (
        "the time that an agent and its runner have to react to a stop",
        worker_config::STOP_WAIT,
    ),
    (
        "the time that a turn has to finish at an incompatible upgrade",
        worker_config::TURN_WAIT,
    ),
];

/// The source that says a time is ctxloom's own choice.
pub const DEFAULT_SOURCE: &str = "default";

/// One line of `config show`: `ask.wait   5m   default`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    pub name: String,
    pub seconds: u64,
    pub source: String,
}

/// "10s", "5m", "24h", "2d": a time as `config show` prints it.
pub fn short_time(text: &str) -> Option<u64> {
    let (digits, unit) = text.split_at(text.find(|c: char| !c.is_ascii_digit())?);
    let n: u64 = digits.parse().ok()?;
    let seconds = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86_400,
        _ => return None,
    };
    Some(n * seconds)
}

pub fn settings(ran: &Ran) -> Result<Vec<Setting>, Failure> {
    ran.stdout
        .lines()
        // The flag that lets a role with its prompts off run on the host is a line too, `name on|off source`: no time.
        .filter(|l| {
            !l.trim().is_empty()
                && !l.starts_with(worker_config::ALLOW_PROMPTS_OFF_ON_HOST)
                && !l.starts_with(worker_config::TITLE_MODEL)
                && !l.starts_with(worker_config::LIBRARY_DIR)
                && !l.starts_with(worker_config::TRUST_PROJECTS)
                && !l.starts_with(worker_config::BUILD_FOLDERS)
                && !l.starts_with(worker_config::IGNORED_SIZE)
                && !l.starts_with(worker_config::GUARDS_ALLOW_LOST_FOR)
        })
        .map(|line| {
            let words: Vec<&str> = line.split_whitespace().collect();
            match words.as_slice() {
                [name, time, source] => Ok(Setting {
                    name: (*name).to_string(),
                    seconds: short_time(time).ok_or_else(|| {
                        wrong(format!("`{}`: not a time in the line: {line}", ran.line))
                    })?,
                    source: (*source).to_string(),
                }),
                _ => Err(wrong(format!(
                    "`{}`: a line that is not `name time source`: {line}",
                    ran.line
                ))),
            }
        })
        .collect()
}

/// `config show` says that the time named by `words` is `seconds`, as ctxloom's own choice.
pub fn time_is_default(ran: &Ran, words: &str, seconds: u64) -> Check {
    let name = SETTING_NAMES
        .iter()
        .find(|(w, _)| *w == words)
        .map(|(_, n)| *n)
        .ok_or_else(|| wrong(format!("no setting is called: {words}")))?;
    let all = settings(ran)?;
    let found = all.iter().find(|s| s.name == name).ok_or_else(|| {
        wrong(format!(
            "`config show` has no line for {name}: {}",
            ran.stdout
        ))
    })?;
    expect(found.seconds == seconds, || {
        format!("{name} is {} seconds, not {seconds}", found.seconds)
    })?;
    expect(found.source == DEFAULT_SOURCE, || {
        format!(
            "{name} comes from {:?}, not from {DEFAULT_SOURCE:?}",
            found.source
        )
    })
}

// --- the worker list and worker show --------------------------------------------------------------------------------------------

/// A row of `worker list`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkerRow {
    pub name: String,
    pub role: String,
    pub state: String,
    pub orchestrator: Option<String>,
    pub title: Option<String>,
    /// `state_kind` of the row: `starts-again`, `given-up`, `working` ...
    pub kind: String,
    /// The moment the program says it starts the agent again (unix seconds), when it does.
    pub at: Option<u64>,
    /// The moment the program says that a usage limit lifts (unix seconds), when it does.
    pub until: Option<u64>,
    /// How many times it has tried, as the row says.
    pub tries: u64,
}

/// One run of a worker, as `worker show` lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunLine {
    pub number: u64,
    pub since: String,
    pub until: Option<String>,
    /// `working` while it runs, else how it ended, in one of the words of the proposal.
    pub how: String,
}

impl RunLine {
    pub fn ended(&self) -> bool {
        self.until.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkerInfo {
    pub row: WorkerRow,
    pub folder: String,
    pub branch: String,
    pub program: String,
    pub model: String,
    /// Newest first.
    pub runs: Vec<RunLine>,
}

fn text_of(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_string()
}

fn option_of(value: &Value, key: &str) -> Option<String> {
    value[key]
        .as_str()
        .filter(|s| !s.is_empty() && *s != "-")
        .map(String::from)
}

/// The seconds since 1970 of a time in the one form that JSON has for a time: `2026-12-23T04:26:40Z`, RFC 3339 in UTC. Another form is none.
pub fn rfc3339_seconds(text: &str) -> Option<u64> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let number = |part: &str| part.parse::<i64>().ok();
    let mut d = date.split('-');
    let (year, month, day) = (number(d.next()?)?, number(d.next()?)?, number(d.next()?)?);
    let mut t = time.split(':');
    let (hour, minute) = (number(t.next()?)?, number(t.next()?)?);
    // The seconds may have a part of a second (`40.5`, as the text of a `Timestamp` with nanoseconds is): the whole second counts.
    let seconds = t.next()?;
    let (whole, part) = match seconds.split_once('.') {
        Some((whole, part)) => (whole, Some(part)),
        None => (seconds, None),
    };
    let second = number(whole)?;
    if part.is_some_and(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    if d.next().is_some()
        || t.next().is_some()
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
    {
        return None;
    }
    // Days from 1970-01-01 to the civil date, by the days-from-civil algorithm.
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let of_era = y.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let of_day = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    let days = era * 146_097 + of_day - 719_468;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).ok()
}

/// The time that `seconds` since 1970 are, in that form: what a fake program says in its JSON.
pub fn rfc3339_text(seconds: u64) -> String {
    let days = i64::try_from(seconds / 86_400).unwrap_or(0);
    let day = seconds % 86_400;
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
        "{year:04}-{month:02}-{date:02}T{:02}:{:02}:{:02}Z",
        day / 3600,
        day % 3600 / 60,
        day % 60
    )
}

fn row(value: &Value) -> WorkerRow {
    WorkerRow {
        name: text_of(value, "name"),
        role: text_of(value, "role"),
        state: text_of(value, "state"),
        orchestrator: option_of(value, "orchestrator"),
        title: option_of(value, "title"),
        kind: text_of(value, "state_kind"),
        at: value["at"].as_str().and_then(rfc3339_seconds),
        until: value["until"].as_str().and_then(rfc3339_seconds),
        tries: value["tries"].as_u64().unwrap_or(0),
    }
}

/// The command printed nothing, or said only what a command line parser says of a word it does not know: the program has no such
/// command yet.
pub fn not_a_command(ran: &Ran) -> bool {
    ran.said().trim().is_empty()
        || ran.stderr.contains("unrecognized subcommand")
        || ran.stderr.contains("unexpected argument")
}

/// The JSON a command printed, which must be there: nothing printed is a command the program does not have.
pub fn json_of(ran: &Ran) -> Result<Value, Failure> {
    if not_a_command(ran) {
        return Err(Failure::new(
            Why::NotBuilt,
            format!(
                "`{}` printed nothing that is its own (code {:?}): the program has no such command yet: {}",
                ran.line,
                ran.code,
                ran.stderr.lines().next().unwrap_or_default()
            ),
        ));
    }
    expect(ran.succeeded(), || {
        format!(
            "`{}` ended with {:?}, said: {}",
            ran.line,
            ran.code.or(ran.signal),
            ran.said()
        )
    })?;
    serde_json::from_str(&ran.stdout).map_err(|e| {
        wrong(format!(
            "`{}` did not print JSON ({e}): {}",
            ran.line, ran.stdout
        ))
    })
}

impl World {
    /// Runs `ctxloom <args> --json` without it being "the last command" of the scenario, and reads what it printed.
    pub fn json(&mut self, args: &str) -> Result<Value, Failure> {
        let words = crate::world::split_words(args)
            .ok_or_else(|| wrong(format!("not a command: {args}")))?;
        let mut words: Vec<String> = words;
        words.extend(["--format".into(), "json".into()]);
        let ran = self.d.run(&words)?;
        json_of(&ran)
    }

    pub fn worker_rows(&mut self) -> Result<Vec<WorkerRow>, Failure> {
        let value = self.json("worker list")?;
        let rows = value
            .as_array()
            .ok_or_else(|| wrong("`worker list --format json` did not print an array"))?;
        Ok(rows.iter().map(row).collect())
    }

    /// The row of a worker in the list: a worker the list does not have is a wrong answer.
    pub fn worker_row(&mut self, name: &str) -> Result<WorkerRow, Failure> {
        self.worker_rows()?
            .into_iter()
            .find(|r| r.name == name)
            .ok_or_else(|| wrong(format!("the worker list has no worker {name}")))
    }

    pub fn worker_info(&mut self, name: &str) -> Result<WorkerInfo, Failure> {
        let value = self.json(&format!("worker show {name}"))?;
        let runs = value["runs"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|r| RunLine {
                        number: r["number"].as_u64().unwrap_or(0),
                        since: text_of(r, "since"),
                        until: option_of(r, "until"),
                        how: text_of(r, "how"),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(WorkerInfo {
            row: row(&value),
            folder: text_of(&value, "folder"),
            branch: text_of(&value, "branch"),
            program: text_of(&value, "program"),
            model: text_of(&value, "model"),
            runs,
        })
    }
}

/// The signal number of a name as the scenarios write it.
fn signal_number(name: &str) -> Option<i32> {
    Some(match name {
        "SIGKILL" => libc::SIGKILL,
        "SIGTERM" => libc::SIGTERM,
        "SIGINT" => libc::SIGINT,
        "SIGHUP" => libc::SIGHUP,
        _ => return None,
    })
}

/// Whether a run's end, as `worker show` words it, is the `because` of a scenario ("its agent exited with code 3", "it was stopped",
/// "of a usage limit", ...). `Err` where the words are none this module knows.
pub fn end_matches(how: &str, because: &str) -> Result<bool, Failure> {
    let because = because.trim().trim_start_matches("because ").trim();
    let exit = Regex::new(r"^its agent exited(?: with code (\d+))?$").expect("regex");
    if let Some(found) = exit.captures(because) {
        // An exit in a turn that nobody asked for is a crash (WORKER-LOST), and the proposal names both.
        return Ok(match found.get(1).map(|m| m.as_str()) {
            Some(n) => {
                how == format!("exited (code {n})")
                    || how == format!("crashed: exit code {n} in a turn")
            }
            None => how.starts_with("exited (code") || how.starts_with("crashed: exit code"),
        });
    }
    let signal = Regex::new(r"^(?:as a failure, )?its agent killed by (SIG\w+)$").expect("regex");
    if let Some(found) = signal.captures(because) {
        let name = found.get(1).map_or("", |m| m.as_str());
        let number = signal_number(name)
            .ok_or_else(|| crate::reasons::undecided(format!("how an end by {name} is said")))?;
        return Ok(how == format!("crashed: killed by signal {number}"));
    }
    Ok(match because {
        "it was stopped" | "they were stopped" => how.starts_with("stopped by "),
        "its agent could not start" => how.starts_with("could not start"),
        "of an upgrade" => how == "ended for an upgrade",
        "of a usage limit" => how == "usage limit",
        other => {
            return Err(crate::reasons::undecided(format!(
                "how a run that ended {other:?} is said: the proposal has no such end"
            )))
        }
    })
}

/// `HH:MM` of a time on ctxloom's clock, as the lists show a time. The test home has no time zone, so it is UTC.
pub fn clock_time(unix_seconds: u64) -> String {
    let day = unix_seconds % 86_400;
    format!("{:02}:{:02}", day / 3600, day % 3600 / 60)
}

// --- the inbox --------------------------------------------------------------------------------------------------------------

/// An entry of `inbox list`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// The entry's own harp name.
    pub name: String,
    /// `permission`, `may be lost`, `given up`.
    pub kind: String,
    pub from: String,
    pub until: Option<String>,
    pub what: String,
    /// How it ended, for an entry that has (`inbox list --all`).
    pub how: Option<String>,
}

pub const KIND_ASK: &str = "permission";
pub const KIND_LOST: &str = "may be lost";
pub const KIND_GIVEN_UP: &str = "given up";
pub const KIND_NOTICE: &str = "notice";

impl World {
    pub fn inbox(&mut self) -> Result<Vec<Entry>, Failure> {
        self.inbox_listed("inbox list")
    }

    /// What `inbox list --all` shows: what is open and what has ended, each with how.
    pub fn inbox_all(&mut self) -> Result<Vec<Entry>, Failure> {
        self.inbox_listed("inbox list --all")
    }

    fn inbox_listed(&mut self, command: &str) -> Result<Vec<Entry>, Failure> {
        let value = self.json(command)?;
        let rows = value
            .as_array()
            .ok_or_else(|| wrong("`inbox list --format json` did not print an array"))?;
        Ok(rows
            .iter()
            .map(|r| Entry {
                name: text_of(r, "name"),
                kind: text_of(r, "kind"),
                from: text_of(r, "from"),
                until: option_of(r, "until"),
                what: text_of(r, "what"),
                how: option_of(r, "how"),
            })
            .collect())
    }

    /// The agent of `worker` has asked, and the program has taken the ask. [inferred] A stand-in agent says `asking` before its
    /// ask is made, and the program reads its clock for the time of the ask only when it has it: a scenario that moves the clock before
    /// then moves the time of the ask with it.
    pub fn wait_ask_taken(&mut self, worker: &str) -> Result<(), Failure> {
        self.wait_event(worker, "asking", 1)?;
        let until = std::time::Instant::now() + self.list_wait;
        // The ask reaches the inbox from the runner by its own way (a fact, then a projection): the entry is what shows that the program
        // has the ask, and its time. What is on its way is waited for, the backstop being the deadline of the lists.
        while self.inbox_of(KIND_ASK, worker)?.is_empty() {
            if std::time::Instant::now() >= until {
                return Err(wrong(format!(
                    "the inbox holds no ask of {worker}, which its agent has made"
                )));
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        Ok(())
    }

    /// The entries of the inbox of `kind` that come from `from`.
    pub fn inbox_of(&mut self, kind: &str, from: &str) -> Result<Vec<Entry>, Failure> {
        Ok(self
            .inbox()?
            .into_iter()
            .filter(|e| e.kind == kind && e.from == from)
            .collect())
    }
}

/// An entry of the inbox of `kind` from `from` whose `what` holds `text`.
pub fn entries_with(entries: &[Entry], kind: &str, from: &str, text: &str) -> usize {
    entries
        .iter()
        .filter(|e| e.kind == kind && e.from == from && e.what.contains(text))
        .count()
}

/// What `daemon status` says serves: `daemon: serving (pid 123) since ...`; the number of the process.
pub fn serving_pid(status: &str) -> Option<u32> {
    let re = Regex::new(r"daemon: serving \(pid (\d+)\)").expect("regex");
    re.captures(status)
        .and_then(|c| c.get(1))
        .and_then(|m| m.as_str().parse().ok())
}

#[cfg(test)]
#[path = "said.test.rs"]
mod tests;
