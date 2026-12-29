//! DefaultRunList: the runner's list of what its run has seen, one row for each event, in a table of the
//! host's, each row with the sequence of its event: an event told again changes nothing.

use angzarr_store_sqlite::sqlx::{self, SqlitePool};

use angzarr_embedded::markup::RetryableStatus;

use crate::domain::*;

/// The table, made if there is none: the stream's root and the event's sequence are its key.
pub const CREATE: &str = "CREATE TABLE IF NOT EXISTS run_list (root BLOB NOT NULL, sequence INTEGER NOT NULL, kind TEXT NOT NULL, text TEXT NOT NULL, PRIMARY KEY (root, sequence))";

/// `Default` is what the generated `register()` asks of every component, though this one is registered by
/// `register_run_list` with the host's pool: a list with no pool fails each event as a bug.
#[derive(Clone, Debug, Default)]
pub struct DefaultRunList {
    pub pool: Option<SqlitePool>,
    /// The row is never written: the process is killed in the middle of the handling, its entry in the outbox still there.
    pub stall: bool,
}

impl DefaultRunList {
    async fn row(&self, ctx: &ProjectionContext, kind: &str, text: &str) -> Result<(), Bug> {
        if self.stall {
            std::future::pending::<()>().await;
        }
        let pool = self
            .pool
            .as_ref()
            .ok_or_else(|| Bug::new("pin-proof-list-without-pool"))?;
        let root = ctx.stream().root.clone().unwrap_or_default().value.to_vec();
        let sequence = i64::try_from(ctx.sequence()).unwrap_or(i64::MAX);
        sqlx::query(
            "INSERT OR REPLACE INTO run_list (root, sequence, kind, text) VALUES (?, ?, ?, ?)",
        )
        .bind(root)
        .bind(sequence)
        .bind(kind)
        .bind(text)
        .execute(pool)
        .await
        .map(|_| ())
        .map_err(|e| {
            Bug::new("pin-proof-list-write")
                .arg("why", e)
                .retryable(RetryableStatus::Unavailable)
        })
    }
}

impl RunList for DefaultRunList {
    async fn posted(&mut self, event: &Posted, ctx: &ProjectionContext) -> Result<(), Bug> {
        self.row(ctx, "posted", &event.text).await
    }

    async fn handed_over(
        &mut self,
        event: &HandedOver,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        self.row(ctx, "handed_over", &event.text).await
    }

    async fn stream_deleted(&mut self, _ctx: &ProjectionContext) -> Result<(), Bug> {
        Ok(())
    }

    async fn stream_ended(&mut self, _ctx: &ProjectionContext) -> Result<(), Bug> {
        Ok(())
    }
}
