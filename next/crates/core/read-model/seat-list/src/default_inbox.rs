//! The inbox: what needs the person. A message that a person's seat was given and no turn answered when its run ended may have been
//! lost; a seat that was given up is the person's to look at. Each entry has a name of its own, made from where it came from, so
//! that an event told again makes the same entry and no other.

use angzarr_store_sqlite::sqlx::{self, Row as _, SqlitePool};
use seat::domain::{MessageAccepted, RunEnded, RunWished, SeatGivenUp, SeatOpened};

use crate::domain::*;
use crate::table::{entry_name, failed, pool_of, root_of, sequence_of};

/// The kinds of entry that this projector makes, as the column holds them.
pub const MAY_BE_LOST: i64 = 5;
pub const GIVEN_UP: i64 = 6;

#[derive(Clone, Debug, Default)]
pub struct DefaultInbox {
    pub pool: Option<SqlitePool>,
}

impl DefaultInbox {
    /// One entry, named from its place in the seat's stream and what it is about.
    async fn entry(
        &self,
        ctx: &ProjectionContext,
        message: &str,
        kind: i64,
        sender: Option<String>,
        what: String,
        detail: String,
    ) -> Result<(), Bug> {
        let pool = pool_of(self.pool.as_ref())?;
        let root = root_of(ctx);
        let sequence = sequence_of(ctx);
        let seat: String = sqlx::query("SELECT name FROM inbox_seats WHERE root = ?")
            .bind(&root)
            .fetch_optional(pool)
            .await
            .map_err(|why| failed("seat-list-write", &why))?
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
        .map_err(|why| failed("seat-list-write", &why))?
        .is_some();
        if exists {
            return Ok(());
        }
        let mut input = root.clone();
        input.extend_from_slice(&sequence.to_be_bytes());
        input.extend_from_slice(message.as_bytes());
        let mut names: Vec<String> = Vec::new();
        for row in sqlx::query("SELECT name FROM inbox_entries")
            .fetch_all(pool)
            .await
            .map_err(|why| failed("seat-list-write", &why))?
        {
            names.push(row.get(0));
        }
        let name = entry_name(&input, |candidate| names.iter().any(|n| n == candidate))
            .ok_or_else(|| Bug::new("seat-list-entry-name"))?;
        sqlx::query(
            "INSERT OR IGNORE INTO inbox_entries (name, root, sequence, message, kind, seat, sender, what, detail)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(name)
        .bind(root)
        .bind(sequence)
        .bind(message)
        .bind(kind)
        .bind(&seat)
        .bind(sender.unwrap_or(seat.clone()))
        .bind(what)
        .bind(detail)
        .execute(pool)
        .await
        .map(|_| ())
        .map_err(|why| failed("seat-list-write", &why))
    }
}

impl Inbox for DefaultInbox {
    async fn seat_opened(&mut self, e: &SeatOpened, ctx: &ProjectionContext) -> Result<(), Bug> {
        sqlx::query("INSERT OR IGNORE INTO inbox_seats (root, name) VALUES (?, ?)")
            .bind(root_of(ctx))
            .bind(&e.name)
            .execute(pool_of(self.pool.as_ref())?)
            .await
            .map(|_| ())
            .map_err(|why| failed("seat-list-write", &why))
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
        .map_err(|why| failed("seat-list-write", &why))
    }

    async fn run_ended(&mut self, e: &RunEnded, ctx: &ProjectionContext) -> Result<(), Bug> {
        let pool = pool_of(self.pool.as_ref())?;
        for id in &e.maybe_lost {
            let found =
                sqlx::query("SELECT sender, text FROM inbox_texts WHERE root = ? AND id = ?")
                    .bind(root_of(ctx))
                    .bind(id)
                    .fetch_optional(pool)
                    .await
                    .map_err(|why| failed("seat-list-write", &why))?;
            let (sender, text): (String, String) =
                found.map_or_else(Default::default, |row| (row.get(0), row.get(1)));
            // The person's own messages are the person's to know of; the orchestrator's are told of.
            let sender = (!sender.is_empty()).then_some(sender);
            self.entry(ctx, id, MAY_BE_LOST, sender, text.clone(), text)
                .await?;
        }
        Ok(())
    }

    async fn seat_given_up(&mut self, e: &SeatGivenUp, ctx: &ProjectionContext) -> Result<(), Bug> {
        let what = format!(
            "given up after {} ({} tries)",
            time_words(e.after.as_secs()),
            e.tries
        );
        self.entry(ctx, "", GIVEN_UP, None, what.clone(), what)
            .await
    }

    /// A seat that was given up and is wished a run again (it was resumed, or something was sent to it) is no longer given up.
    async fn run_wished(&mut self, _: &RunWished, ctx: &ProjectionContext) -> Result<(), Bug> {
        sqlx::query("DELETE FROM inbox_entries WHERE root = ? AND kind = ?")
            .bind(root_of(ctx))
            .bind(GIVEN_UP)
            .execute(pool_of(self.pool.as_ref())?)
            .await
            .map(|_| ())
            .map_err(|why| failed("seat-list-write", &why))
    }

    async fn stream_deleted(&mut self, _: &ProjectionContext) -> Result<(), Bug> {
        Ok(())
    }

    async fn stream_ended(&mut self, _: &ProjectionContext) -> Result<(), Bug> {
        Ok(())
    }
}

/// A time as a person sets it, in the largest unit that holds it exactly: "2d", "90m", "45s".
fn time_words(seconds: i64) -> String {
    [(86_400, "d"), (3_600, "h"), (60, "m")]
        .into_iter()
        .find(|(unit, _)| seconds > 0 && seconds % unit == 0)
        .map_or_else(
            || format!("{seconds}s"),
            |(unit, name)| format!("{}{name}", seconds / unit),
        )
}

#[cfg(test)]
mod tests {
    use super::time_words;

    #[test]
    fn a_time_is_told_in_the_largest_unit_that_holds_it_exactly() {
        assert_eq!(time_words(5400), "90m");
        assert_eq!(time_words(172_800), "2d");
        assert_eq!(time_words(7200), "2h");
        assert_eq!(time_words(45), "45s");
    }
}
