//! The daemon's store as the build 4f3deac18 (the first that says "worker") wrote it (the file `worker-4f3deac18-daemon-store.db`, from the
//! acceptance scenario RUN-PLACE-002), opened by the daemon of this build: its records are read, the daemon goes on with them, and
//! a message that was pending in the file is delivered once. The file was written before the outbox: its events have no entries, so
//! what was pending in it is given by the one catch-up of every handler that the daemon asks at its start (without it, nothing is: the
//! test of the pending wish is red).

mod common;

use std::path::Path;

use angzarr_store_sqlite::sqlx;
use common::*;

const CHILD: &str = "brisk-copper-moth";

async fn quiet(node: &Node) {
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
}

/// The world, with the older store in place of the daemon's file.
#[expect(
    clippy::disallowed_methods,
    reason = "a test copies a fixture into a directory of its own"
)]
fn world_over_the_older_store(name: &str) -> World {
    let world = World::new(name);
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../../../core/application/daemon-app/tests/fixtures/worker-4f3deac18-daemon-store.db",
    );
    std::fs::copy(from, world.db()).expect("a copy of the fixture");
    world
}

/// What the file held at the moment before the daemon was killed with the child's first run wished and not yet started: the child's
/// stream up to and including `RunWished`, every cursor on it at the end of that prefix but the one of the reactor that starts runners,
/// which stands on the wish. A prefix of a stream with cursors inside it is a state that the earlier build was in.
async fn killed_with_the_wish_pending(file: &Path) {
    use angzarr_store_sqlite::sqlx::{
        sqlite::SqliteConnectOptions, Connection as _, SqliteConnection,
    };
    let root = worker_rules::worker_root(CHILD).to_vec();
    let mut pool = SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(file))
        .await
        .expect("the store opens");
    let cut =
        sqlx::query("DELETE FROM events WHERE domain = 'worker' AND root = ? AND sequence > 3")
            .bind(root.clone())
            .execute(&mut pool)
            .await
            .expect("the stream is cut");
    assert_eq!(cut.rows_affected(), 15);
    for (handler, next) in [("%", 4), ("reactor-start-runner", 3)] {
        sqlx::query(
            "UPDATE positions SET next = ? WHERE handler LIKE ? AND domain = 'worker' AND root = ?",
        )
        .bind(next)
        .bind(handler)
        .bind(root.clone())
        .execute(&mut pool)
        .await
        .expect("the cursors are set");
    }
    pool.close().await.expect("closed");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_store_of_the_earlier_build_is_read_and_gone_on_with_and_nothing_handled_is_handled_again(
) {
    let world = world_over_the_older_store("stored-goes-on");
    let node = world.start().await;
    quiet(&node).await;
    let before = names(&worker_events(&node, CHILD).await);
    assert_eq!(before.len(), 19, "{before:?}");
    assert!(
        world.runners.started().is_empty() && world.model.asked().is_empty(),
        "what was handled is not handled again: {:?}",
        world.runners.started()
    );
    // Going on: a new worker is opened in the same store, and the old stream is what it was.
    let (_, run) = open_terminal(&node, "new-worker", "planner").await;
    assert!(!run.is_empty());
    quiet(&node).await;
    assert_eq!(names(&worker_events(&node, CHILD).await), before);
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wish_that_was_pending_in_the_older_store_is_carried_out_once_also_across_a_kill() {
    let world = world_over_the_older_store("stored-pending");
    killed_with_the_wish_pending(&world.db()).await;
    let node = world.start().await;
    quiet(&node).await;
    assert_eq!(
        world.runners.started(),
        [(CHILD.to_owned(), format!("{CHILD}.1"))],
        "the pending wish is carried out, once"
    );
    node.kill();
    let node = world.start().await;
    quiet(&node).await;
    assert_eq!(
        world.runners.count(&format!("{CHILD}.1")),
        1,
        "and not again by the next start"
    );
    node.shutdown().await;
}
