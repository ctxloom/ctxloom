//! The inbox: what needs the person. A message that a person's worker was given and no turn answered when its run ended may have been
//! lost; a worker that was given up is the person's to look at. Each entry has a name of its own, made from where it came from, so
//! that an event told again makes the same entry and no other.

use angzarr_store_sqlite::sqlx::{self, Row as _, SqlitePool};
use worker::domain::{
    AskEnded, AskHow, AskRaised, MessageAccepted, MessageMaybeLost, RunEnded, RunWished,
    StartNoted, WorkerClosed, WorkerGivenUp, WorkerOpened,
};

use crate::domain::*;
use crate::table::{entry_name, failed, pool_of, root_of, sequence_of};
use words::domain::Ending;

/// The kinds of entry that this projector makes, as the column holds them.
pub const PERMISSION: i64 = 1;
pub const MAY_BE_LOST: i64 = 5;
pub const GIVEN_UP: i64 = 6;
pub const NOTICE: i64 = 7;

#[derive(Clone, Debug, Default)]
pub struct DefaultInbox {
    pub pool: Option<SqlitePool>,
}

impl DefaultInbox {
    /// What a person's worker may have lost, each as an entry the person decides: its sender, and what it said. A message that the next run
    /// was given as well says so (`twice`).
    async fn perhaps_lost(
        &self,
        ctx: &ProjectionContext,
        ids: &[String],
        twice: bool,
    ) -> Result<(), Bug> {
        let pool = pool_of(self.pool.as_ref())?;
        for id in ids {
            let found =
                sqlx::query("SELECT sender, text FROM inbox_texts WHERE root = ? AND id = ?")
                    .bind(root_of(ctx))
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(|why| failed("worker-list-write", &why))?;
            let (sender, text): (String, String) =
                found.map_or_else(Default::default, |row| (row.get(0), row.get(1)));
            // The person's own messages are the person's to know of; the orchestrator's are told of.
            let sender = (!sender.is_empty()).then_some(sender);
            let detail = match twice {
                true => format!(
                    "{text} (it may have been given twice: the new run was given it as well)"
                ),
                false => text.clone(),
            };
            self.entry(ctx, id, MAY_BE_LOST, sender, text.clone(), detail)
                .await
                .map(drop)?;
        }
        Ok(())
    }

    /// One entry, named from its place in the worker's stream and what it is about.
    async fn entry(
        &self,
        ctx: &ProjectionContext,
        message: &str,
        kind: i64,
        sender: Option<String>,
        what: String,
        detail: String,
    ) -> Result<Option<String>, Bug> {
        let pool = pool_of(self.pool.as_ref())?;
        let root = root_of(ctx);
        let sequence = sequence_of(ctx);
        let worker: String = sqlx::query("SELECT name FROM inbox_workers WHERE root = ?")
            .bind(&root)
            .fetch_optional(pool)
            .await
            .map_err(|why| failed("worker-list-write", &why))?
            .map(|row| row.get(0))
            .unwrap_or_default();
        let exists = sqlx::query(
            "SELECT 1 FROM inbox_entries WHERE root = ? AND sequence = ? AND message = ?",
        )
        .bind(&root)
        .bind(sequence)
        .bind(message)
        .fetch_optional(pool)
        .await
        .map_err(|why| failed("worker-list-write", &why))?
        .is_some();
        if exists {
            return Ok(None);
        }
        let mut input = root.clone();
        input.extend_from_slice(&sequence.to_be_bytes());
        input.extend_from_slice(message.as_bytes());
        let mut names: Vec<String> = Vec::new();
        for row in sqlx::query("SELECT name FROM inbox_entries")
            .fetch_all(pool)
            .await
            .map_err(|why| failed("worker-list-write", &why))?
        {
            names.push(row.get(0));
        }
        let name = entry_name(&input, |candidate| names.iter().any(|n| n == candidate))
            .ok_or_else(|| Bug::new("worker-list-entry-name"))?;
        sqlx::query(
            "INSERT OR IGNORE INTO inbox_entries (name, root, sequence, message, kind, worker, sender, what, detail)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&name)
        .bind(root)
        .bind(sequence)
        .bind(message)
        .bind(kind)
        .bind(&worker)
        .bind(sender.unwrap_or(worker.clone()))
        .bind(what)
        .bind(detail)
        .execute(pool)
        .await
        .map(|_| Some(name))
        .map_err(|why| failed("worker-list-write", &why))
    }
}

/// What was said of a worker that was given up is over when a run is wished for it again (it was resumed, or written to) or when
/// it is closed: the entry ends, once, as the first end stands.
async fn end_given_up(pool: &SqlitePool, ctx: &ProjectionContext, how: &str) -> Result<(), Bug> {
    sqlx::query(
        "INSERT OR IGNORE INTO inbox_marks (name, how, at)
         SELECT name, ?, 0 FROM inbox_entries WHERE root = ? AND kind IN (?, ?)",
    )
    .bind(how)
    .bind(root_of(ctx))
    .bind(GIVEN_UP)
    .bind(NOTICE)
    .execute(pool)
    .await
    .map(|_| ())
    .map_err(|why| failed("worker-list-write", &why))
}

/// A span in the largest whole unit it fills (`2d`, `90m`, `45s`), as the settings are written.
fn span(seconds: i64) -> String {
    for (unit, name) in [(86_400, "d"), (3_600, "h"), (60, "m")] {
        if seconds > 0 && seconds % unit == 0 {
            return format!("{}{name}", seconds / unit);
        }
    }
    format!("{seconds}s")
}

/// What an ask would do, in a line a person can read: `Bash: rm -rf build/`. A program that sent no command is shown its input whole.
fn ask_text(tool: &str, input: &[u8]) -> String {
    let said = String::from_utf8_lossy(input);
    let shown = serde_json::from_slice::<serde_json::Value>(input)
        .ok()
        .and_then(|v| v.get("command").and_then(|c| c.as_str()).map(str::to_owned))
        .unwrap_or_else(|| said.into_owned());
    format!("{tool}: {shown}")
}

impl Inbox for DefaultInbox {
    async fn worker_opened(
        &mut self,
        e: &WorkerOpened,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        sqlx::query("INSERT OR IGNORE INTO inbox_workers (root, name) VALUES (?, ?)")
            .bind(root_of(ctx))
            .bind(&e.name)
            .execute(pool_of(self.pool.as_ref())?)
            .await
            .map(|_| ())
            .map_err(|why| failed("worker-list-write", &why))
    }

    async fn message_accepted(
        &mut self,
        e: &MessageAccepted,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        sqlx::query(
            "INSERT OR IGNORE INTO inbox_texts (root, id, sender, text) VALUES (?, ?, ?, ?)",
        )
        .bind(root_of(ctx))
        .bind(&e.text.id)
        .bind(&e.text.from)
        .bind(&e.text.text)
        .execute(pool_of(self.pool.as_ref())?)
        .await
        .map(|_| ())
        .map_err(|why| failed("worker-list-write", &why))
    }

    async fn run_ended(&mut self, e: &RunEnded, ctx: &ProjectionContext) -> Result<(), Bug> {
        if matches!(
            e.ending,
            Ending::RecordDamaged | Ending::OldAgentRuns | Ending::GuardLost | Ending::StartRefused
        ) {
            // A notice, which ends when a run is wished for the worker again (what the person did about it, or a wake).
            let what = e.detail.clone();
            self.entry(ctx, &e.run, NOTICE, None, what.clone(), what)
                .await
                .map(drop)?;
        }
        self.perhaps_lost(ctx, &e.maybe_lost, false).await?;
        Ok(())
    }

    async fn message_maybe_lost(
        &mut self,
        e: &MessageMaybeLost,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        self.perhaps_lost(ctx, std::slice::from_ref(&e.message), e.given_twice)
            .await
    }

    /// A worker that goes on without what it was opened with: a notice, which ends when a run is wished for the worker again, like the
    /// others. What is shown is names only.
    async fn start_noted(&mut self, e: &StartNoted, ctx: &ProjectionContext) -> Result<(), Bug> {
        self.entry(ctx, &e.run, NOTICE, None, e.text.clone(), e.text.clone())
            .await
            .map(drop)
    }

    async fn worker_given_up(
        &mut self,
        e: &WorkerGivenUp,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        let what = format!(
            "given up after {} ({} tries): it kept crashing; resume it, write to it or close it",
            span(e.after.as_secs()),
            e.tries
        );
        self.entry(ctx, "", GIVEN_UP, None, what.clone(), what)
            .await
            .map(drop)
    }

    /// An ask waits for the person. What is shown is the tool and what it would do, as the program sent it: the command when the input
    /// has one, else the input whole. It appears here and nowhere else (no log), and what is cut for length is cut where it is shown.
    async fn ask_raised(&mut self, e: &AskRaised, ctx: &ProjectionContext) -> Result<(), Bug> {
        let what = ask_text(&e.tool, &e.input);
        let named = self
            .entry(ctx, &e.call, PERMISSION, None, what.clone(), what)
            .await?;
        let Some(name) = named else {
            return Ok(());
        };
        let until = e.until.as_second();
        sqlx::query(
            "INSERT OR IGNORE INTO inbox_asks (name, until, options, run) VALUES (?, ?, ?, ?)",
        )
        .bind(name)
        .bind(until)
        .bind(e.options.join("\n"))
        .bind(&e.run)
        .execute(pool_of(self.pool.as_ref())?)
        .await
        .map(|_| ())
        .map_err(|why| failed("worker-list-write", &why))
    }

    /// The ask ended once, as its run says: its entry is marked so, and is not open any more.
    async fn ask_ended(&mut self, e: &AskEnded, ctx: &ProjectionContext) -> Result<(), Bug> {
        let how = match e.how {
            AskHow::Answered => "answered",
            AskHow::Declined => "declined",
            AskHow::Closed => "closed",
        };
        sqlx::query(
            "INSERT OR IGNORE INTO inbox_marks (name, how, at)
             SELECT name, ?, ? FROM inbox_entries WHERE root = ? AND message = ? AND kind = ?",
        )
        .bind(how)
        .bind(e.at.as_second())
        .bind(root_of(ctx))
        .bind(&e.call)
        .bind(PERMISSION)
        .execute(pool_of(self.pool.as_ref())?)
        .await
        .map(|_| ())
        .map_err(|why| failed("worker-list-write", &why))
    }

    async fn run_wished(&mut self, _: &RunWished, ctx: &ProjectionContext) -> Result<(), Bug> {
        end_given_up(pool_of(self.pool.as_ref())?, ctx, "resumed").await
    }

    async fn worker_closed(
        &mut self,
        _: &WorkerClosed,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        end_given_up(pool_of(self.pool.as_ref())?, ctx, "closed").await
    }

    async fn stream_deleted(&mut self, _: &ProjectionContext) -> Result<(), Bug> {
        Ok(())
    }

    async fn stream_ended(&mut self, _: &ProjectionContext) -> Result<(), Bug> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::span;

    #[test]
    fn a_time_is_told_in_the_largest_unit_that_holds_it_exactly() {
        assert_eq!(span(5400), "90m");
        assert_eq!(span(172_800), "2d");
        assert_eq!(span(7200), "2h");
        assert_eq!(span(45), "45s");
    }
}
