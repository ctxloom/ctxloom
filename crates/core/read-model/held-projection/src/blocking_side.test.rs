//! The blocking side: where a read model's lock may be taken.

use angzarr_embedded::v1::{Cover, EventBook};
use angzarr_embedded::{Any, PayloadError};

use super::{run, spawn_blocking};
use crate::{Held, Model};

#[derive(Default)]
struct Probed;

impl Model for Probed {
    const NAME: &'static str = "probed";

    fn project(&mut self, _book: &EventBook) -> Result<(), PayloadError> {
        Ok(())
    }

    fn view(&self, _cover: &Cover) -> Option<Any> {
        None
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(1)
        .build()
        .unwrap()
}

fn panic_text(joined: Result<(), tokio::task::JoinError>) -> String {
    let payload = joined.expect_err("it panicked").into_panic();
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| payload.downcast_ref::<&str>().map(ToString::to_string))
        .unwrap_or_default()
}

/// A thread outside any task may take a model's lock, since it waits on no one's behalf.
#[test]
fn test_a_lock_on_a_plain_thread_is_free() {
    let held: Held<Probed> = Held::default();
    drop(held.lock());
    let runtime = runtime();
    runtime.block_on(async { drop(held.lock()) });
}

/// A model's lock, try-lock and behind-read are all allowed inside a closure marked as the blocking side.
#[test]
fn test_a_lock_on_the_blocking_side_is_free() {
    let held: Held<Probed> = Held::default();
    let runtime = runtime();
    let answered = runtime.block_on(async {
        let held = held.clone();
        spawn_blocking(move || {
            drop(held.lock());
            drop(held.try_lock());
            held.behind()
        })
        .await
    });
    assert!(answered.unwrap().is_empty());
}

/// Taking a model's lock inside an async task panics and names the lock, so a fold can never park an async worker.
#[test]
fn test_a_lock_taken_in_a_task_is_refused_naming_the_lock() {
    let held: Held<Probed> = Held::default();
    let runtime = runtime();
    let joined = runtime.block_on(async { tokio::spawn(async move { drop(held.lock()) }).await });
    let text = panic_text(joined);
    assert!(text.contains("`probed` locked inside a task"), "{text}");
}

/// The non-waiting `try_lock` and `try_behind` entry points are refused in a task just as `lock` is.
#[test]
fn test_a_try_lock_and_a_try_behind_in_a_task_are_refused_too() {
    let held: Held<Probed> = Held::default();
    let runtime = runtime();
    let one = held.clone();
    let tried = runtime.block_on(async { tokio::spawn(async move { drop(one.try_lock()) }).await });
    assert!(panic_text(tried).contains("`probed` locked inside a task"));
    let behind =
        runtime.block_on(async { tokio::spawn(async move { drop(held.try_behind()) }).await });
    assert!(panic_text(behind).contains("`probed` locked inside a task"));
}

/// A plain `spawn_blocking` thread is not the blocking side until the closure is marked, because the pool also runs work that is not a read model's.
#[test]
fn test_an_unmarked_blocking_task_is_refused() {
    let held: Held<Probed> = Held::default();
    let runtime = runtime();
    let joined =
        runtime.block_on(async { tokio::task::spawn_blocking(move || drop(held.lock())).await });
    assert!(panic_text(joined).contains("`probed` locked inside a task"));
}

/// The blocking-side mark belongs to the closure, not the pool thread: a reused thread is refused again once the marked closure ends, even if it panicked.
#[test]
fn test_the_mark_ends_with_the_marked_closure() {
    let held: Held<Probed> = Held::default();
    let runtime = runtime();
    let marked = held.clone();
    runtime
        .block_on(async { spawn_blocking(move || drop(marked.lock())).await })
        .unwrap();
    let panicked = runtime.block_on(async { spawn_blocking(|| run(|| panic!("inside"))).await });
    assert!(panicked.is_err());
    let joined =
        runtime.block_on(async { tokio::task::spawn_blocking(move || drop(held.lock())).await });
    assert!(panic_text(joined).contains("`probed` locked inside a task"));
}

/// Nested blocking-side marks are fine and the lock is still allowed inside them.
#[test]
fn test_marks_nest() {
    let held: Held<Probed> = Held::default();
    let runtime = runtime();
    runtime
        .block_on(async {
            spawn_blocking(move || {
                run(|| run(|| ()));
                drop(held.lock());
            })
            .await
        })
        .unwrap();
}

/// The kernel hands a commit to the projector from whatever task made it, so the fold takes its own lock on the blocking side whichever thread dispatch was called on.
#[test]
fn test_a_fold_dispatched_from_a_task_takes_its_lock_on_the_blocking_side() {
    use angzarr_embedded::angzarr_router::cpb::ProjectRequest;
    use angzarr_embedded::v1::Uuid;
    use angzarr_embedded::ProjectorHandler;

    let held: Held<Probed> = Held::default();
    let runtime = runtime();
    let book = EventBook {
        cover: Some(Cover {
            aggregate: "d".to_string(),
            root: Some(Uuid::from_bytes([1; 16])),
            edition: None,
        }),
        pages: Vec::new(),
        snapshot: None,
        next_sequence: Some(angzarr_embedded::v1::Sequence::at(0)),
    };
    let folding = held.clone();
    let folded = runtime.block_on(async move {
        tokio::spawn(async move {
            folding
                .dispatch(&ProjectRequest {
                    events: Some(book),
                    resequenced: false,
                })
                .await
                .map(|_| ())
        })
        .await
    });
    folded.expect("the fold did not panic").expect("it folded");
}

/// Every reader of a model (behind, next_of, last_recorded) goes through the one guarded entry path, so each is refused in a task.
#[test]
fn test_every_reader_of_a_model_is_refused_in_a_task() {
    let held: Held<Probed> = Held::default();
    let runtime = runtime();
    let readers: [fn(&Held<Probed>); 3] = [
        |held| drop(held.behind()),
        |held| {
            let _ = held.next_of("d", &[1; 16]);
        },
        |held| {
            let _ = held.last_recorded("d", &[1; 16]);
        },
    ];
    for reader in readers {
        let held = held.clone();
        let joined =
            runtime.block_on(async move { tokio::spawn(async move { reader(&held) }).await });
        assert!(panic_text(joined).contains("`probed` locked inside a task"));
    }
}
