//! Feeds: per-stream catch-up from a resume point (plan 6; listener plan 5).
//! The cursor is `(cover, next_sequence)` of ONE stream; nothing here is a
//! position across streams. No transport: in process, a
//! [`Follow`] is polled.

use std::sync::Arc;

use angzarr_embedded::v1::{Cover, EventPage, Uuid};
use run_ports::Edge;

use crate::error::AppError;
use crate::gate::{failed, owns};
use crate::identity::Identity;

/// Where one stream's reader is: the next sequence it wants.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub domain: String,
    pub root: Uuid,
    pub next_sequence: u64,
}

impl Cursor {
    /// The start of `cover`'s stream.
    pub fn start(cover: &Cover) -> Cursor {
        Cursor {
            domain: cover.aggregate.clone(),
            root: cover.root.clone().unwrap_or_default(),
            next_sequence: 0,
        }
    }

    pub fn cover(&self) -> Cover {
        Cover {
            aggregate: self.domain.clone(),
            root: Some(self.root.clone()),
            edition: None,
        }
    }
}

/// `cover` from `from` for `who`: empty for a stream `who` does not own, as
/// for one that is absent, so existence cannot be probed (listener plan 4.3).
async fn read<E: Edge>(
    edge: &E,
    who: &Identity,
    cover: &Cover,
    from: u64,
) -> Result<Vec<EventPage>, AppError> {
    if !owns(who, cover) {
        return Ok(Vec::new());
    }
    edge.events(cover, from).await.map_err(failed)
}

pub struct Feeds<E: Edge> {
    edge: Arc<E>,
}

impl<E: Edge> Feeds<E> {
    pub fn new(edge: Arc<E>) -> Feeds<E> {
        Feeds { edge }
    }

    /// One read of `cover` from `from`, for `who`. A stream `who` does not own
    /// reads as an absent stream: empty, never an error (listener plan 4.3).
    pub async fn read(
        &self,
        who: &Identity,
        cover: &Cover,
        from: u64,
    ) -> Result<Vec<EventPage>, AppError> {
        read(&*self.edge, who, cover, from).await
    }

    /// Follow one stream from `cursor`, for `who`.
    pub fn follow(&self, who: Identity, cursor: Cursor) -> Follow<E> {
        Follow {
            edge: Arc::clone(&self.edge),
            who,
            cursor,
        }
    }
}

/// A resumable reader of one stream.
pub struct Follow<E: Edge> {
    edge: Arc<E>,
    who: Identity,
    cursor: Cursor,
}

impl<E: Edge> Follow<E> {
    /// The pages at or above the cursor, which then moves past them: no gap and
    /// no duplicate by construction. Empty when nothing is new.
    pub async fn next(&mut self) -> Result<Vec<EventPage>, AppError> {
        let pages = read(
            &*self.edge,
            &self.who,
            &self.cursor.cover(),
            self.cursor.next_sequence,
        )
        .await?;
        if let Some(last) = pages.last() {
            self.cursor.next_sequence = last.sequence.as_ref().map_or(0, |at| at.sequence) + 1;
        }
        Ok(pages)
    }

    /// Where this reader is: save it to resume after a dropped connection.
    pub fn cursor(&self) -> Cursor {
        self.cursor.clone()
    }
}

#[cfg(test)]
#[path = "feeds.test.rs"]
mod tests;
