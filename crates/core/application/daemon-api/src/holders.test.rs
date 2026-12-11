use std::future::Future;
use std::sync::Arc;

use super::Holders;

/// Whether `future` is still pending after one poll.
fn pending_now<F: Future>(future: F) -> bool {
    let mut future = std::pin::pin!(future);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    future.as_mut().poll(&mut cx).is_pending()
}

/// Ending with nobody holding returns at once instead of waiting.
#[tokio::test]
async fn test_end_with_no_holder_returns_at_once() {
    Holders::default().end().await;
}

/// End stays pending while a holder still holds, and completes once the holder lets go.
#[tokio::test]
async fn test_end_waits_for_a_holder_that_has_not_let_go() {
    let holders = Holders::default();
    let held = holders.hold();
    assert!(pending_now(holders.end()), "a holder still holds");
    drop(held);
    holders.end().await;
    assert_eq!(holders.open(), 0);
}

/// A holder is told the end has begun, and its letting go is what releases the waiting end.
#[tokio::test]
async fn test_a_holder_is_told_to_end_and_its_end_releases_end() {
    let holders = Holders::default();
    let held = holders.hold();
    let told = holders.clone();
    let task = tokio::spawn(async move {
        told.ended().await;
        drop(held);
    });
    holders.end().await;
    task.await.unwrap();
    assert_eq!(holders.open(), 0);
}

/// A holder that registers after the end began is told so at once, not left waiting for a signal that already went.
#[tokio::test]
async fn test_a_holder_registered_after_the_end_sees_it_at_once() {
    let holders = Holders::default();
    holders.end().await;
    let _held = holders.hold();
    holders.ended().await;
}

/// A holder released on a different thread still wakes the waiting end.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_a_release_from_another_thread_wakes_end() {
    let holders = Holders::default();
    let held = Arc::new(std::sync::Mutex::new(Some(holders.hold())));
    let releasing = Arc::clone(&held);
    let ended = tokio::spawn({
        let holders = holders.clone();
        async move { holders.end().await }
    });
    tokio::task::spawn_blocking(move || drop(releasing.lock().unwrap().take()))
        .await
        .unwrap();
    ended.await.unwrap();
}
