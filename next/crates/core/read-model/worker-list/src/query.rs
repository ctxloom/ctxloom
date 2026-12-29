//! The questions: rows of the three tables, and what the port says of them. A question reads what is projected so far; a command
//! that shows what it changed waits for the projector by name first.

use std::path::PathBuf;
use std::time::Duration;

use angzarr_store_sqlite::sqlx::sqlite::SqliteRow;
use angzarr_store_sqlite::sqlx::{self, Row as _, SqlitePool};
use worker_ports::{
    At, End, Entry, EntryKind, MessageId, RunLine, State, StateKind, Turn, TurnHow, TurnMessage,
    Way, WorkerDetail, WorkerName, WorkerRow,
};

use crate::default_inbox::{GIVEN_UP, MAY_BE_LOST, PERMISSION};

const CHILD: i64 = 2;
const ONE_OFF: i64 = 3;

/// One row of the list, whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListRow {
    pub root: Vec<u8>,
    pub name: String,
    pub child: bool,
    /// A one-off request: its run is on record, and it is in no list of workers.
    pub one_off: bool,
    pub orchestrator: String,
    pub role: String,
    pub program: String,
    pub model: String,
    pub folder: String,
    pub branch: String,
    pub title: String,
    pub conversation: String,
    /// The present run's id, and whether it lives.
    pub run: String,
    pub run_number: u32,
    pub live: bool,
    pub connected: bool,
    pub unanswered: u32,
    pub stopping: bool,
    pub stopped: bool,
    pub closing: bool,
    pub closed: bool,
    pub given_up: bool,
    pub due_at: i64,
    pub tries: u32,
    pub limit_hit: bool,
    pub since: i64,
}

fn at(seconds: i64) -> At {
    At::from_unix(Duration::from_secs(u64::try_from(seconds).unwrap_or(0)))
}

fn count(row: &SqliteRow, column: &str) -> u32 {
    u32::try_from(row.get::<i64, _>(column)).unwrap_or(0)
}

fn flag(row: &SqliteRow, column: &str) -> bool {
    row.get::<i64, _>(column) != 0
}

impl ListRow {
    fn of(row: &SqliteRow) -> ListRow {
        ListRow {
            root: row.get("root"),
            name: row.get("name"),
            child: row.get::<i64, _>("kind") == CHILD,
            one_off: row.get::<i64, _>("kind") == ONE_OFF,
            orchestrator: row.get("orchestrator"),
            role: row.get("role"),
            program: row.get("program"),
            model: row.get("model"),
            folder: row.get("folder"),
            branch: row.get("branch"),
            title: row.get("title"),
            conversation: row.get("conversation"),
            run: row.get("run"),
            run_number: count(row, "run_number"),
            live: flag(row, "live"),
            connected: flag(row, "connected"),
            unanswered: count(row, "unanswered"),
            stopping: flag(row, "stopping"),
            stopped: flag(row, "stopped"),
            closing: flag(row, "closing"),
            closed: flag(row, "closed"),
            given_up: flag(row, "given_up"),
            due_at: row.get("due_at"),
            tries: count(row, "tries"),
            limit_hit: flag(row, "limit_hit"),
            since: row.get("since"),
        }
    }

    /// What the worker is doing, in the words of the list.
    pub fn state(&self) -> State {
        let mut state = State::of(StateKind::Idle);
        match () {
            () if self.given_up => state = State::of(StateKind::GivenUp),
            () if self.live && (self.stopping || self.closing) => {
                state = State::of(StateKind::Stopping);
                state.since = Some(at(self.since));
            }
            // A program that waits out its limit by itself: live, and not working, until it goes on.
            () if self.live && self.limit_hit => {
                state = State::of(StateKind::UsageLimit);
                state.until = (self.due_at > 0).then(|| at(self.due_at));
            }
            () if self.live && !self.connected => {
                state = State::of(StateKind::Starting);
                state.since = Some(at(self.since));
            }
            () if self.live => {
                state = State::of(if self.unanswered > 0 {
                    StateKind::Working
                } else {
                    StateKind::Idle
                });
                state.since = Some(at(self.since));
            }
            () if self.due_at > 0 && self.limit_hit => {
                state = State::of(StateKind::UsageLimit);
                state.until = Some(at(self.due_at));
            }
            () if self.due_at > 0 => {
                state = State::of(StateKind::StartsAgain);
                state.at = Some(at(self.due_at));
                state.tries = self.tries;
            }
            () if self.stopped || self.closed || self.closing => {
                state = State::of(StateKind::Stopped);
            }
            () => {}
        }
        state
    }

    pub fn row(&self) -> WorkerRow {
        WorkerRow {
            name: WorkerName::from(self.name.as_str()),
            role: self.role.clone(),
            state: self.state(),
            orchestrator: (!self.orchestrator.is_empty())
                .then(|| WorkerName::from(self.orchestrator.as_str())),
            title: (!self.title.is_empty()).then(|| self.title.clone()),
        }
    }
}

/// One run of a worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunRow {
    pub run: String,
    pub number: u32,
    pub since: i64,
    pub until: i64,
    pub ended: bool,
    pub ending: i32,
    pub code: i32,
    pub signal: i32,
    pub cause: i32,
    pub by: String,
    pub detail: String,
}

impl RunRow {
    /// How it ended, in the words of the commands.
    fn end(&self) -> End {
        const EXITED: i32 = 1;
        const KILLED: i32 = 2;
        const STOPPED: i32 = 3;
        const COULD_NOT_START: i32 = 4;
        const LIMIT: i32 = 5;
        const LOST: i32 = 6;
        const CLEARED: i32 = 40;
        const RECORD_DAMAGED: i32 = 60;
        const UPGRADE: i32 = 61;
        const OLD_AGENT_RUNS: i32 = 62;
        const GUARD_LOST: i32 = 63;
        const START_REFUSED: i32 = 64;
        // Worker's `Cause::Crash`: an end that nobody asked for.
        const CRASH: i32 = 2;
        if !self.ended {
            return End::Running;
        }
        match self.ending {
            STOPPED => End::StoppedBy {
                worker: (!self.by.is_empty()).then(|| WorkerName::from(self.by.as_str())),
            },
            COULD_NOT_START | RECORD_DAMAGED | OLD_AGENT_RUNS | GUARD_LOST | START_REFUSED => {
                End::CouldNotStart {
                    detail: self.detail.clone(),
                }
            }
            LIMIT => End::UsageLimit,
            UPGRADE => End::Upgrade,
            LOST => End::RunnerLost,
            CLEARED => End::Cleared,
            KILLED => End::CrashedSignal {
                signal: self.signal,
            },
            EXITED if self.cause == CRASH && self.code != 0 => End::CrashedExit { code: self.code },
            _ => End::Exited { code: self.code },
        }
    }

    fn line(&self) -> RunLine {
        RunLine {
            number: self.number,
            since: at(self.since),
            until: self.ended.then(|| at(self.until)),
            end: self.end(),
        }
    }
}

/// Every worker, in the order they were opened.
pub async fn list(pool: &SqlitePool) -> Result<Vec<ListRow>, sqlx::Error> {
    let rows = sqlx::query("SELECT * FROM worker_list ORDER BY rowid")
        .fetch_all(pool)
        .await?;
    Ok(rows.iter().map(ListRow::of).collect())
}

/// The worker that has this name.
pub async fn row_named(pool: &SqlitePool, name: &str) -> Result<Option<ListRow>, sqlx::Error> {
    let row = sqlx::query("SELECT * FROM worker_list WHERE name = ?")
        .bind(name)
        .fetch_optional(pool)
        .await?;
    Ok(row.as_ref().map(ListRow::of))
}

/// The runs of a worker, newest first.
pub async fn runs_of(pool: &SqlitePool, root: &[u8]) -> Result<Vec<RunRow>, sqlx::Error> {
    let rows = sqlx::query("SELECT * FROM worker_runs WHERE root = ? ORDER BY number DESC")
        .bind(root)
        .fetch_all(pool)
        .await?;
    Ok(rows
        .iter()
        .map(|row| RunRow {
            run: row.get("run"),
            number: count(row, "number"),
            since: row.get("since"),
            until: row.get("until"),
            ended: flag(row, "ended"),
            ending: i32::try_from(row.get::<i64, _>("ending")).unwrap_or(0),
            code: i32::try_from(row.get::<i64, _>("code")).unwrap_or(0),
            signal: i32::try_from(row.get::<i64, _>("signal")).unwrap_or(0),
            cause: i32::try_from(row.get::<i64, _>("cause")).unwrap_or(0),
            by: row.get("by"),
            detail: row.get("detail"),
        })
        .collect())
}

impl ListRow {
    /// What `show` says of the worker, given its runs.
    pub fn detail(&self, runs: &[RunRow]) -> WorkerDetail {
        WorkerDetail {
            row: self.row(),
            folder: PathBuf::from(&self.folder),
            branch: self.branch.clone(),
            program: self.program.clone(),
            model: self.model.clone(),
            children: Vec::new(),
            runs: runs.iter().map(RunRow::line).collect(),
        }
    }
}

fn way_of(way: i64) -> Way {
    match way {
        2 => Way::Steer,
        3 => Way::Urgent,
        4 => Way::Interrupt,
        _ => Way::Wake,
    }
}

fn how_of(how: i64) -> TurnHow {
    match how {
        2 => TurnHow::Failed,
        3 => TurnHow::Cut,
        4 => TurnHow::Limit,
        _ => TurnHow::Answered,
    }
}

/// The finished turns of a worker in the order they finished, each with the messages it answered. [inferred] A turn that was cut
/// says so; a cut at the worker's size limit is the runner's and is not told here.
pub async fn turns_of(pool: &SqlitePool, root: &[u8]) -> Result<Vec<Turn>, sqlx::Error> {
    let turns = sqlx::query("SELECT * FROM tr_turns WHERE root = ? ORDER BY sequence")
        .bind(root)
        .fetch_all(pool)
        .await?;
    let mut told = Vec::new();
    for turn in &turns {
        let ids: Vec<String> =
            serde_json::from_str(&turn.get::<String, _>("messages")).unwrap_or_default();
        let messages = messages_of(pool, root, &ids).await?;
        let how = how_of(turn.get("how"));
        told.push(Turn {
            messages,
            text: turn.get("text"),
            how,
            cut: how == TurnHow::Cut,
        });
    }
    Ok(told)
}

/// What the person did with an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Marks {
    Resent,
    Dismissed,
    /// An ask the person answered and the run took.
    Answered,
    /// An ask nobody answered in time.
    Declined,
    /// An ask closed with its turn or its run, or a child that was given up and was then closed.
    Closed,
    /// A child that was given up and has been resumed or written to: a run was wished for it.
    Resumed,
}

impl Marks {
    /// The word that says how the entry ended.
    pub fn word(self) -> &'static str {
        match self {
            Marks::Resent => "resent",
            Marks::Dismissed => "dismissed",
            Marks::Answered => "answered",
            Marks::Declined => "declined",
            Marks::Closed => "closed",
            Marks::Resumed => "resumed",
        }
    }
}

/// A mark and when it was made.
pub type MarkAt = (Marks, At);

/// One entry of the inbox, whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntryRow {
    pub entry: Entry,
    pub message: String,
    pub worker: String,
    /// Who wrote what the entry is about, as the worker's own record has it; the worker's own name when the person wrote it.
    pub sender: String,
    pub mark: Option<MarkAt>,
    /// For a permission: the options of the program, in its words, and the run whose agent asked.
    pub options: Vec<String>,
    pub run: String,
}

fn kind_of(kind: i64) -> EntryKind {
    match kind {
        PERMISSION => EntryKind::Permission,
        GIVEN_UP => EntryKind::GivenUp,
        MAY_BE_LOST => EntryKind::MayBeLost,
        _ => EntryKind::Notice,
    }
}

/// Every entry that the person has not dealt with, oldest first.
pub async fn entries(pool: &SqlitePool) -> Result<Vec<EntryRow>, sqlx::Error> {
    let rows = sqlx::query(
        "SELECT e.*, m.how AS how, m.at AS marked_at, a.until AS until, a.options AS options, a.run AS run,
                (SELECT kind FROM worker_list s WHERE s.root = e.root) AS worker_kind
         FROM inbox_entries e LEFT JOIN inbox_marks m ON m.name = e.name LEFT JOIN inbox_asks a ON a.name = e.name
         ORDER BY e.rowid",
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .iter()
        .map(|row| {
            let how: Option<String> = row.get("how");
            let marked: Option<i64> = row.get("marked_at");
            let until: Option<i64> = row.get("until");
            let options: Option<String> = row.get("options");
            let run: String = row.get::<Option<String>, _>("run").unwrap_or_default();
            // An entry of a one-off request names its run: the request has no worker that a person knows.
            let one_off =
                row.get::<Option<i64>, _>("worker_kind") == Some(ONE_OFF) && !run.is_empty();
            EntryRow {
                entry: Entry {
                    name: row.get("name"),
                    kind: kind_of(row.get("kind")),
                    // An entry is for a worker, whoever wrote what it is about.
                    from: WorkerName::from(if one_off {
                        run.clone()
                    } else {
                        row.get::<String, _>("worker")
                    }),
                    until: until.map(at),
                    what: row.get("what"),
                    how: row.get::<Option<String>, _>("how"),
                },
                message: row.get("message"),
                worker: row.get("worker"),
                sender: row.get("sender"),
                mark: how.map(|how| (mark_of(&how), at(marked.unwrap_or(0)))),
                options: options
                    .filter(|o| !o.is_empty())
                    .map_or_else(Vec::new, |o| o.split('\n').map(str::to_owned).collect()),
                run,
            }
        })
        .collect())
}

fn mark_of(how: &str) -> Marks {
    match how {
        "resent" => Marks::Resent,
        "answered" => Marks::Answered,
        "declined" => Marks::Declined,
        "closed" => Marks::Closed,
        "resumed" => Marks::Resumed,
        _ => Marks::Dismissed,
    }
}

/// Says that the person dealt with an entry. Once: the first mark stands.
pub async fn mark_entry(
    pool: &SqlitePool,
    name: &str,
    how: Marks,
    when: At,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT OR IGNORE INTO inbox_marks (name, how, at) VALUES (?, ?, ?)")
        .bind(name)
        .bind(how.word())
        .bind(i64::try_from(when.since_epoch().as_secs()).unwrap_or(i64::MAX))
        .execute(pool)
        .await
        .map(|_| ())
}

/// The messages with these ids, as the worker accepted them, in the order of `ids`; one that the worker never accepted is left out.
pub async fn messages_of(
    pool: &SqlitePool,
    root: &[u8],
    ids: &[String],
) -> Result<Vec<TurnMessage>, sqlx::Error> {
    let mut messages = Vec::new();
    for id in ids {
        let row = sqlx::query("SELECT * FROM tr_messages WHERE root = ? AND id = ?")
            .bind(root)
            .bind(id)
            .fetch_optional(pool)
            .await?;
        if let Some(row) = row {
            let sender: String = row.get("sender");
            messages.push(TurnMessage {
                id: MessageId::from(id.as_str()),
                from: (sender != "you" && !sender.is_empty())
                    .then(|| WorkerName::from(sender.as_str())),
                way: way_of(row.get("way")),
                text: row.get("text"),
                again: flag(&row, "retry"),
            });
        }
    }
    Ok(messages)
}

/// A turn that ended, as a watcher needs it: where it came in the worker's stream, which turn of which run it was, how many bytes of its
/// text were recorded as pieces, and the worker's copy of its whole text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ended {
    pub sequence: i64,
    pub run: String,
    pub turn: u32,
    pub pieces: u64,
    pub how: TurnHow,
    pub text: String,
}

/// The turns of a worker that ended after `after`, oldest first, and the sequence of the last turn that ended (none: 0).
pub async fn ended_after(
    pool: &SqlitePool,
    root: &[u8],
    after: i64,
) -> Result<(Vec<Ended>, i64), sqlx::Error> {
    let rows =
        sqlx::query("SELECT * FROM tr_turns WHERE root = ? AND sequence > ? ORDER BY sequence")
            .bind(root)
            .bind(after)
            .fetch_all(pool)
            .await?;
    let ended = rows
        .iter()
        .map(|row| Ended {
            sequence: row.get("sequence"),
            run: row.get("run"),
            turn: u32::try_from(row.get::<i64, _>("turn")).unwrap_or(0),
            pieces: u64::try_from(row.get::<i64, _>("pieces")).unwrap_or(0),
            how: how_of(row.get("how")),
            text: row.get("text"),
        })
        .collect();
    let last: Option<i64> = sqlx::query_scalar("SELECT MAX(sequence) FROM tr_turns WHERE root = ?")
        .bind(root)
        .fetch_one(pool)
        .await?;
    Ok((ended, last.unwrap_or(0)))
}

/// Whether the turn `turn` of `run` has ended: the transcript holds it.
pub async fn turn_has_ended(
    pool: &SqlitePool,
    root: &[u8],
    run: &str,
    turn: u32,
) -> Result<bool, sqlx::Error> {
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM tr_turns WHERE root = ? AND run = ? AND turn = ?")
            .bind(root)
            .bind(run)
            .bind(i64::from(turn))
            .fetch_one(pool)
            .await?;
    Ok(count > 0)
}

#[cfg(test)]
#[path = "query.test.rs"]
mod tests;
