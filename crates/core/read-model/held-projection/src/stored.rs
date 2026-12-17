//! A catch-up's positions over a held model's own projection: the marks
//! committed with its rows ARE where it is, so a catch-up resumes from them and
//! records nothing of its own.

use std::sync::Arc;

use angzarr_embedded::angzarr_bus::Positions;
use angzarr_embedded::angzarr_ports::{Arg, BoxFuture, Cause, StoreError, Unavailability};
use angzarr_embedded::v1::{Cover, Uuid};
use projection_ports::{Projection, ProjectionError};

/// The projection's marks as a catch-up's positions (`CatchUp::tracked`).
/// Not atomic with outputs: a projector's.
pub struct StoredPositions {
    store: Arc<dyn Projection>,
}

impl StoredPositions {
    pub fn new(store: Arc<dyn Projection>) -> StoredPositions {
        StoredPositions { store }
    }
}

/// `failed` as the store's own "unavailable", which a catch-up holds and
/// retries: the next step reads the marks again. It is worded by this
/// crate's port message, `projection-ports-unavailable`.
fn unavailable(failed: ProjectionError) -> StoreError {
    StoreError::Unavailable {
        class: Unavailability::Transient,
        cause: Cause::new(
            "projection-ports-unavailable",
            [
                ("projection", Arg::Str(String::new())),
                ("ext_err_txt", Arg::Str(failed.to_string())),
            ],
        ),
    }
}

impl Positions for StoredPositions {
    fn atomic_with_outputs(&self) -> bool {
        false
    }

    /// Nothing to record: the fold committed the mark with its rows.
    fn record<'a>(
        &'a self,
        _name: &'a str,
        _stream: &'a Cover,
        _moved: (u64, u64),
    ) -> BoxFuture<'a, Result<(), StoreError>> {
        Box::pin(async { Ok(()) })
    }

    fn marks<'a>(&'a self, _name: &'a str) -> BoxFuture<'a, Result<Vec<(Cover, u64)>, StoreError>> {
        Box::pin(async move {
            let marks = self.store.marks().map_err(unavailable)?;
            Ok(marks
                .into_iter()
                .filter(|mark| mark.next > 0)
                .map(|mark| {
                    let root = (!mark.root.is_empty()).then(|| Uuid {
                        value: mark.root.into(),
                    });
                    (
                        Cover {
                            aggregate: mark.domain,
                            root,
                            edition: mark.edition,
                        },
                        mark.next,
                    )
                })
                .collect())
        })
    }
}

#[cfg(test)]
#[path = "stored.test.rs"]
mod tests;
