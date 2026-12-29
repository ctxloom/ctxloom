//! A run that lives keeps its key across a restart of the daemon, whatever the list says of it. The list is a projection: a run that was
//! wished and not yet projected when the daemon was killed is a run that lives, and its runner must still be able to ask.

mod common;

use angzarr_store_sqlite::sqlx;
use common::*;
use runner_wire::RunnerAsks as _;

#[tokio::test(flavor = "multi_thread")]
async fn a_run_that_is_wished_and_not_yet_projected_keeps_its_key_when_the_daemon_is_started_again()
{
    let world = World::new("key-kept");
    let node = world.start().await;
    let (worker, run) = open_terminal(&node, "own", "planner").await;
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
    // The projection lags behind the record: as far as the list knows, the run does not live.
    let pool = node.daemon().pool.clone();
    node.on(async move {
        sqlx::query("UPDATE worker_list SET live = 0")
            .execute(&pool)
            .await
            .expect("the list changes");
    })
    .await;
    node.kill();
    let node = world.start().await;
    // What the runner reads is the record on disk; the key in it must still open the door.
    let asking =
        runner_wire_grpc::GrpcAsks::new(world.fs(), world.places.run_door(&run), worker.as_str());
    let listed = asking.list_workers().await;
    assert!(listed.is_ok(), "a run that lives lost its key: {listed:?}");
    node.shutdown().await;
}
