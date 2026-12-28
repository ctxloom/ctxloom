//! The transcript: every message the worker accepted, once by its id, and every finished turn with the ids it answered. A turn is
//! read with its messages when it is asked for.

use angzarr_store_sqlite::sqlx::{self, SqlitePool};
use worker::domain::{MessageAccepted, TurnDone};

use crate::domain::*;
use crate::table::{failed, pool_of, root_of, sequence_of};

/// What is called when a turn is recorded.
#[derive(Clone)]
pub struct News(pub std::sync::Arc<dyn Fn() + Send + Sync>);

impl std::fmt::Debug for News {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("news")
    }
}

#[derive(Clone, Debug, Default)]
pub struct DefaultTranscript {
    pub pool: Option<SqlitePool>,
    /// Told when a turn is recorded, so that whoever watches the worker looks again.
    pub news: Option<News>,
}

impl Transcript for DefaultTranscript {
    async fn message_accepted(
        &mut self,
        e: &MessageAccepted,
        ctx: &ProjectionContext,
    ) -> Result<(), Bug> {
        sqlx::query(
            "INSERT OR IGNORE INTO tr_messages (root, id, sequence, sender, way, text, retry) VALUES (?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(root_of(ctx))
        .bind(&e.text.id)
        .bind(sequence_of(ctx))
        .bind(&e.text.from)
        .bind(i64::from(i32::from(e.text.way)))
        .bind(&e.text.text)
        .bind(i64::from(e.text.retry))
        .execute(pool_of(self.pool.as_ref())?)
        .await
        .map(|_| ())
        .map_err(|why| failed("worker-list-write", &why))
    }

    async fn turn_done(&mut self, e: &TurnDone, ctx: &ProjectionContext) -> Result<(), Bug> {
        let ids = serde_json::to_string(&e.messages).map_err(|_| Bug::new("worker-list-ids"))?;
        sqlx::query(
            "INSERT OR IGNORE INTO tr_turns (root, sequence, run, how, text, messages, turn, pieces) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(root_of(ctx))
        .bind(sequence_of(ctx))
        .bind(&e.run)
        .bind(i64::from(i32::from(e.how)))
        .bind(&e.text)
        .bind(ids)
        .bind(i64::from(e.turn))
        .bind(i64::try_from(e.pieces).unwrap_or(i64::MAX))
        .execute(pool_of(self.pool.as_ref())?)
        .await
        .map_err(|why| failed("worker-list-write", &why))?;
        if let Some(news) = &self.news {
            (news.0)();
        }
        Ok(())
    }

    async fn stream_deleted(&mut self, _: &ProjectionContext) -> Result<(), Bug> {
        Ok(())
    }

    async fn stream_ended(&mut self, _: &ProjectionContext) -> Result<(), Bug> {
        Ok(())
    }
}
