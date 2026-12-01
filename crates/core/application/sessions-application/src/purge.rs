//! Purging a stream the daemon's destroy removes.

use std::convert::Infallible;

use angzarr_embedded::{EventStore, Failure, KernelError, StoreError, StreamRef};
use coded_diagnostic::Report;

use crate::{failed, AppError};

/// A purge that tells the read models, as a commit does: the kernel's
/// announced purge (`Kernel::purge`, `App::purge`), the only purge whose
/// tombstone the inline projectors hear. A store's own `Purge::purge` is
/// never this one: no projector folds it.
pub trait Announcing {
    /// Purge `stream` of the events after its last tombstone, guarded by the
    /// head `expected`; how many events it removed. A stale `expected` is
    /// `KernelError::Store(StoreError::Conflict)`; a projector that failed on
    /// the tombstone (or panicked: `angzarr-embedded-projector-panicked`) is
    /// `Failure::Projection`, the purge committed.
    fn purge(
        &self,
        stream: StreamRef<'_>,
        expected: u64,
    ) -> impl std::future::Future<Output = Result<u64, Failure<Infallible>>> + Send;
}

/// Purge `stream` at the head `store` reports, read again and tried again
/// when another writer moved it in between (head-guarded, angzarr's 14.43),
/// by `purger`, which announces it; how many events it removed.
pub async fn purge<S: EventStore, P: Announcing>(
    store: &S,
    purger: &P,
    stream: StreamRef<'_>,
) -> Result<u64, AppError> {
    let mut tries = 0;
    loop {
        let head = store.head(stream).await.map_err(failed)?.next_sequence;
        match purger.purge(stream, head).await {
            Err(Failure::Kernel(KernelError::Store(StoreError::Conflict { .. }))) if tries < 3 => {
                tries += 1
            }
            Err(other) => return Err(AppError::Failed(Report::of(&other))),
            Ok(removed) => return Ok(removed),
        }
    }
}

#[cfg(test)]
#[path = "purge.test.rs"]
mod tests;
