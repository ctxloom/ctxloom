//! The head-guarded purge: the head just read, tried again on a conflict,
//! the purge itself handed to the one that announces it.

use std::sync::Mutex;

use angzarr_embedded::testing::{block_on_ready, MemoryStore};
use std::convert::Infallible;

use angzarr_embedded::{EventStore, Failure, KernelError, StoreError, StreamRef};
use uuid::Uuid;

use super::{purge, Announcing};

/// An announcing purge that answers what it is scripted to and notes the
/// head each call was guarded by.
struct Scripted {
    answers: Mutex<Vec<Result<u64, Failure<Infallible>>>>,
    guards: Mutex<Vec<u64>>,
}

impl Scripted {
    fn answering(mut answers: Vec<Result<u64, Failure<Infallible>>>) -> Scripted {
        answers.reverse();
        Scripted {
            answers: Mutex::new(answers),
            guards: Mutex::new(Vec::new()),
        }
    }

    fn guards(&self) -> Vec<u64> {
        self.guards.lock().unwrap().clone()
    }
}

impl Announcing for Scripted {
    async fn purge(
        &self,
        _stream: StreamRef<'_>,
        expected: u64,
    ) -> Result<u64, Failure<Infallible>> {
        self.guards.lock().unwrap().push(expected);
        self.answers
            .lock()
            .unwrap()
            .pop()
            .expect("a scripted answer")
    }
}

fn conflict() -> Failure<Infallible> {
    Failure::Kernel(KernelError::Store(StoreError::Conflict {
        stream: Box::default(),
        expected: 0,
        actual: 1,
    }))
}

fn stream() -> (MemoryStore, Uuid) {
    (MemoryStore::default(), Uuid::from_u128(7))
}

/// The purge is guarded by the head the store reports now, and the answer is the count the
/// announcing purge removed.
#[test]
fn test_purge_is_guarded_by_the_head_and_answers_what_was_removed() {
    let (store, root) = stream();
    let purger = Scripted::answering(vec![Ok(5)]);
    let removed = block_on_ready(purge(&store, &purger, StreamRef::main("sessions", root)));
    assert_eq!(removed.unwrap(), 5);
    let head = block_on_ready(store.head(StreamRef::main("sessions", root)))
        .unwrap()
        .next_sequence;
    assert_eq!(purger.guards(), [head]);
}

/// A conflict from a writer that moved the head in between is met by reading the head again and
/// retrying.
#[test]
fn test_purge_is_tried_again_on_a_conflict() {
    let (store, root) = stream();
    let purger = Scripted::answering(vec![Err(conflict()), Err(conflict()), Ok(2)]);
    let removed = block_on_ready(purge(&store, &purger, StreamRef::main("sessions", root)));
    assert_eq!(removed.unwrap(), 2);
    assert_eq!(purger.guards().len(), 3);
}

/// The purge retries a conflict three times and no more, so a stream that keeps moving ends as a
/// failure.
#[test]
fn test_purge_gives_up_after_three_retries() {
    let (store, root) = stream();
    let purger = Scripted::answering(vec![
        Err(conflict()),
        Err(conflict()),
        Err(conflict()),
        Err(conflict()),
    ]);
    let failed = block_on_ready(purge(&store, &purger, StreamRef::main("sessions", root)));
    assert!(failed.is_err());
    assert_eq!(purger.guards().len(), 4);
}

/// A failure that is not a head conflict is returned at once and not retried.
#[test]
fn test_purge_does_not_retry_another_failure() {
    let (store, root) = stream();
    let purger = Scripted::answering(vec![Err(Failure::Kernel(KernelError::Store(
        StoreError::MalformedStream {
            stream: Box::default(),
        },
    )))]);
    let failed = block_on_ready(purge(&store, &purger, StreamRef::main("sessions", root)));
    assert!(failed.is_err());
    assert_eq!(purger.guards().len(), 1);
}
