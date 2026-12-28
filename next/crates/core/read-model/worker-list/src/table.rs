//! The tables, their one way of writing a row that an event told again does not change, and the names of inbox entries.

use angzarr_embedded::markup::RetryableStatus;
use angzarr_store_sqlite::sqlx::{self, SqlitePool};
use harp_core::{name_for, HashSize, NameOptions};

use crate::domain::{Bug, ProjectionContext};

/// Every table, made if there is none. Called once, before the projectors run.
const TABLES: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS worker_list (
        root BLOB PRIMARY KEY, sequence INTEGER NOT NULL, name TEXT NOT NULL UNIQUE, kind INTEGER NOT NULL,
        orchestrator TEXT NOT NULL, role TEXT NOT NULL, program TEXT NOT NULL, model TEXT NOT NULL,
        folder TEXT NOT NULL, branch TEXT NOT NULL, title TEXT NOT NULL, prompts_off INTEGER NOT NULL,
        conversation TEXT NOT NULL DEFAULT '', run TEXT NOT NULL DEFAULT '', run_number INTEGER NOT NULL DEFAULT 0,
        live INTEGER NOT NULL DEFAULT 0, connected INTEGER NOT NULL DEFAULT 0, unanswered INTEGER NOT NULL DEFAULT 0,
        stopping INTEGER NOT NULL DEFAULT 0, stopped INTEGER NOT NULL DEFAULT 0, closing INTEGER NOT NULL DEFAULT 0,
        closed INTEGER NOT NULL DEFAULT 0, given_up INTEGER NOT NULL DEFAULT 0, due_at INTEGER NOT NULL DEFAULT 0,
        tries INTEGER NOT NULL DEFAULT 0, limit_hit INTEGER NOT NULL DEFAULT 0, since INTEGER NOT NULL DEFAULT 0)",
    "CREATE TABLE IF NOT EXISTS worker_runs (
        root BLOB NOT NULL, run TEXT NOT NULL, number INTEGER NOT NULL, since INTEGER NOT NULL,
        until INTEGER NOT NULL DEFAULT 0, ended INTEGER NOT NULL DEFAULT 0, ending INTEGER NOT NULL DEFAULT 0,
        code INTEGER NOT NULL DEFAULT 0, signal INTEGER NOT NULL DEFAULT 0, cause INTEGER NOT NULL DEFAULT 0,
        by TEXT NOT NULL DEFAULT '', detail TEXT NOT NULL DEFAULT '', sequence INTEGER NOT NULL, PRIMARY KEY (root, run))",
    "CREATE TABLE IF NOT EXISTS tr_messages (
        root BLOB NOT NULL, id TEXT NOT NULL, sequence INTEGER NOT NULL, sender TEXT NOT NULL, way INTEGER NOT NULL,
        text TEXT NOT NULL, retry INTEGER NOT NULL, PRIMARY KEY (root, id))",
    "CREATE TABLE IF NOT EXISTS tr_turns (
        root BLOB NOT NULL, sequence INTEGER NOT NULL, run TEXT NOT NULL, how INTEGER NOT NULL, text TEXT NOT NULL,
        messages TEXT NOT NULL, turn INTEGER NOT NULL DEFAULT 0, pieces INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (root, sequence))",
    "CREATE TABLE IF NOT EXISTS inbox_workers (root BLOB PRIMARY KEY, name TEXT NOT NULL)",
    "CREATE TABLE IF NOT EXISTS inbox_texts (
        root BLOB NOT NULL, id TEXT NOT NULL, sender TEXT NOT NULL, text TEXT NOT NULL, PRIMARY KEY (root, id))",
    "CREATE TABLE IF NOT EXISTS inbox_entries (
        name TEXT PRIMARY KEY, root BLOB NOT NULL, sequence INTEGER NOT NULL, message TEXT NOT NULL, kind INTEGER NOT NULL,
        worker TEXT NOT NULL, sender TEXT NOT NULL, what TEXT NOT NULL, detail TEXT NOT NULL,
        UNIQUE (root, sequence, message))",
    // What a permission entry shows besides its text: until when it can be answered, the options of the program, in its words
    // (one on each line), and the run whose agent asked. A table of its own, so that a daemon that has the older tables only grows one.
    "CREATE TABLE IF NOT EXISTS inbox_asks (name TEXT PRIMARY KEY, until INTEGER NOT NULL, options TEXT NOT NULL, run TEXT NOT NULL)",
    // Written by the person's commands, and by the end of an ask: what was resent, dismissed, answered, declined or closed.
    "CREATE TABLE IF NOT EXISTS inbox_marks (name TEXT PRIMARY KEY, how TEXT NOT NULL, at INTEGER NOT NULL DEFAULT 0)",
];

/// What came to a table after it was first made. Each fails, harmlessly, where the column is already there.
const ADDED: &[&str] = &[
    "ALTER TABLE tr_turns ADD COLUMN turn INTEGER NOT NULL DEFAULT 0",
    "ALTER TABLE tr_turns ADD COLUMN pieces INTEGER NOT NULL DEFAULT 0",
];

/// Makes the tables that the projectors and the questions use, if they are not there.
pub async fn create(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    for table in TABLES {
        sqlx::query(*table).execute(pool).await?;
    }
    // Columns that a later version added to a table that an earlier one made: added once, and a table that has them says so.
    for column in ADDED {
        let _ = sqlx::query(*column).execute(pool).await;
    }
    Ok(())
}

/// A projector that fails is retried: the store is there again soon, or the daemon is ending.
pub(crate) fn failed(key: &'static str, why: &sqlx::Error) -> Bug {
    Bug::new(key)
        .arg("why", why)
        .retryable(RetryableStatus::Unavailable)
}

pub(crate) fn pool_of(pool: Option<&SqlitePool>) -> Result<&SqlitePool, Bug> {
    pool.ok_or_else(|| Bug::new("worker-list-without-pool"))
}

pub(crate) fn root_of(ctx: &ProjectionContext) -> Vec<u8> {
    ctx.stream().root.clone().unwrap_or_default().value.to_vec()
}

pub(crate) fn sequence_of(ctx: &ProjectionContext) -> i64 {
    i64::try_from(ctx.sequence()).unwrap_or(i64::MAX)
}

/// A value to write.
pub(crate) enum V {
    I(i64),
    T(String),
}

impl From<i64> for V {
    fn from(v: i64) -> V {
        V::I(v)
    }
}
impl From<bool> for V {
    fn from(v: bool) -> V {
        V::I(i64::from(v))
    }
}
impl From<&str> for V {
    fn from(v: &str) -> V {
        V::T(v.to_owned())
    }
}
impl From<String> for V {
    fn from(v: String) -> V {
        V::T(v)
    }
}

/// One change of a row of the list: columns to set, and a condition on the row besides its sequence. Applied only when the row's
/// sequence is behind the event's, so that an event told again changes nothing.
pub(crate) struct Change<'a> {
    pub table: &'static str,
    pub sets: Vec<(&'static str, V)>,
    /// Raw `column = expression` parts that bind nothing.
    pub raw: Vec<String>,
    /// An extra condition `column = ?` on the row.
    pub only: Option<(&'static str, V)>,
    pub key: &'a str,
}

impl Change<'_> {
    pub(crate) async fn apply(
        self,
        pool: &SqlitePool,
        ctx: &ProjectionContext,
        failure: &'static str,
    ) -> Result<(), Bug> {
        let mut parts: Vec<String> = self.sets.iter().map(|(c, _)| format!("{c} = ?")).collect();
        parts.extend(self.raw.iter().cloned());
        parts.push("sequence = ?".to_owned());
        let extra = self
            .only
            .as_ref()
            .map_or(String::new(), |(c, _)| format!(" AND {c} = ?"));
        let sql = format!(
            "UPDATE {} SET {} WHERE {} = ?{extra} AND sequence < ?",
            self.table,
            parts.join(", "),
            self.key
        );
        // Audited: the table and the column names are this module's own literals; every value is bound.
        let mut query = sqlx::query(sqlx::AssertSqlSafe(sql));
        for (_, v) in &self.sets {
            query = match v {
                V::I(i) => query.bind(*i),
                V::T(t) => query.bind(t.clone()),
            };
        }
        let sequence = sequence_of(ctx);
        query = query.bind(sequence).bind(root_of(ctx));
        if let Some((_, v)) = &self.only {
            query = match v {
                V::I(i) => query.bind(*i),
                V::T(t) => query.bind(t.clone()),
            };
        }
        query
            .bind(sequence)
            .execute(pool)
            .await
            .map(|_| ())
            .map_err(|e| failed(failure, &e))
    }
}

/// The name of an inbox entry: the same for the same input, and not another entry's.
pub fn entry_name(input: &[u8], taken: impl FnMut(&str) -> bool) -> Option<String> {
    name_for(input, &NameOptions::default(), HashSize::Bits64, taken).ok()
}
