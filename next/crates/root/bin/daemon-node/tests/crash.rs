//! A daemon killed with something due: what was due while it was dead happens once, after it is back.

mod common;

use std::time::Duration;

use common::*;
use worker_ports::{CallId, PersonKeeper as _};

async fn quiet(node: &Node) {
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
}

fn count(events: &[worker::domain::WorkerEvent], name: &str) -> usize {
    names(events).iter().filter(|n| *n == name).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_restart_that_fell_due_while_the_daemon_was_dead_is_wished_once_when_it_is_back() {
    let world = World::new("crash-restart");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let runner = Runner::start(&world, "runner.db").await;
    let lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    drop(lock);
    wait_for_event(&node, &child, "RunEnded", 1).await;
    quiet(&node).await;
    node.kill();
    world.advance(FIRST_WAIT + Duration::from_secs(1));
    let node = world.start().await;
    wait_for_event(&node, &child, "RunWished", 2).await;
    quiet(&node).await;
    let events = worker_events(&node, &child).await;
    assert_eq!(count(&events, "RunWished"), 2, "{:?}", names(&events));
    assert_eq!(world.runners.count(&format!("{child}.2")), 1);
    runner.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_that_fell_overdue_while_the_daemon_was_dead_is_ended_by_force_once() {
    let world = World::new("crash-stop");
    let node = world.start().await;
    let (planner, planner_run) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&run).await;
    // What is told to the orchestrator (that its child is stopped) goes to a run that is served: a message to a run that nobody serves
    // waits, and nothing is quiet while it does.
    runner.listen(&planner_run).await;
    let runner_pid = pid();
    world.ending.holds(runner_pid, world.take(&child));
    runner.connected(&child, &run, runner_pid).await;
    runner.begin(&child, &run).await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let worker = child.clone();
    node.on(async move {
        keeper
            .stop_worker(CallId::from("stop"), worker.as_str().into())
            .await
    })
    .await
    .expect("asked");
    quiet(&node).await;
    node.kill();
    world.advance(STOP_WAIT + Duration::from_secs(1));
    let node = world.start().await;
    wait_for_event(&node, &child, "StopOverdue", 1).await;
    wait_for_event(&node, &child, "RunEnded", 1).await;
    quiet(&node).await;
    assert_eq!(world.ending.ended(), [runner_pid], "ended once");
    let events = worker_events(&node, &child).await;
    assert_eq!(count(&events, "StopOverdue"), 1);
    assert_eq!(count(&events, "RunEnded"), 1);
    runner.shutdown().await;
    node.shutdown().await;
}

/// The same, with the alarm gone from the list (so that only the start's own look at what is overdue acts): the stop is on record as
/// overdue all the same, once, and before the run's end, whichever of the two comes first.
#[tokio::test(flavor = "multi_thread")]
async fn an_overdue_stop_is_on_record_whether_the_alarm_or_the_start_finds_it_first() {
    use angzarr_store_sqlite::sqlx::{
        self, sqlite::SqliteConnectOptions, Connection as _, SqliteConnection,
    };
    let world = World::new("crash-stop-no-alarm");
    let node = world.start().await;
    let (planner, planner_run) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&run).await;
    runner.listen(&planner_run).await;
    let runner_pid = pid();
    world.ending.holds(runner_pid, world.take(&child));
    runner.connected(&child, &run, runner_pid).await;
    runner.begin(&child, &run).await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let worker = child.clone();
    node.on(async move {
        keeper
            .stop_worker(CallId::from("stop"), worker.as_str().into())
            .await
    })
    .await
    .expect("asked");
    quiet(&node).await;
    node.kill();
    let mut file =
        SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(world.db()))
            .await
            .expect("the store opens");
    let gone = sqlx::query("DELETE FROM \"projector-scheduler-list\"")
        .execute(&mut file)
        .await
        .expect("the list is emptied");
    assert_eq!(gone.rows_affected(), 1, "the stop's alarm was there");
    file.close().await.expect("closed");
    world.advance(STOP_WAIT + Duration::from_secs(1));
    let node = world.start().await;
    wait_for_event(&node, &child, "RunEnded", 1).await;
    quiet(&node).await;
    let events = worker_events(&node, &child).await;
    assert_eq!(count(&events, "StopOverdue"), 1, "{:?}", names(&events));
    let all = names(&events);
    let at = |name: &str| all.iter().position(|n| n == name).expect("on record");
    assert!(at("StopOverdue") < at("RunEnded"), "{all:?}");
    assert_eq!(world.ending.ended(), [runner_pid], "ended once");
    runner.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_ended_while_the_daemon_was_dead_is_seen_by_its_lock_when_it_is_back() {
    let world = World::new("crash-lock");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let runner = Runner::start(&world, "runner.db").await;
    let lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    quiet(&node).await;
    node.kill();
    drop(lock);
    let node = world.start().await;
    wait_for_event(&node, &child, "RunEnded", 1).await;
    runner.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_lives_through_the_death_of_the_daemon_is_watched_again_and_not_called_gone()
{
    let world = World::new("crash-alive");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let runner = Runner::start(&world, "runner.db").await;
    let lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    quiet(&node).await;
    node.kill();
    let node = world.start().await;
    quiet(&node).await;
    let events = worker_events(&node, &child).await;
    assert_eq!(count(&events, "RunEnded"), 0, "{:?}", names(&events));
    drop(lock);
    wait_for_event(&node, &child, "RunEnded", 1).await;
    runner.shutdown().await;
    node.shutdown().await;
}

/// A run that ended while its runner still held the worker's lock (the runner has a moment more to end): the run wished after it
/// waits for the lock and is started when it is free. The wish is never dropped for a lock that is held.
#[tokio::test(flavor = "multi_thread")]
async fn a_run_wished_while_the_lock_of_the_run_before_is_held_is_started_when_the_lock_is_free() {
    let world = World::new("wish-lock-held");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let runner = Runner::start(&world, "runner.db").await;
    let lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    runner
        .ends(&child, &run, words::domain::Ending::Killed, 1_000_001)
        .await;
    wait_for_event(&node, &child, "RunEnded", 1).await;
    quiet(&node).await;
    world.advance(FIRST_WAIT + Duration::from_secs(1));
    wait_for_event(&node, &child, "RunWished", 2).await;
    quiet(&node).await;
    assert_eq!(world.runners.count(&format!("{child}.2")), 0, "held");
    drop(lock);
    let second = format!("{child}.2");
    tokio::time::timeout(Duration::from_secs(20), async {
        while world.runners.count(&second) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the run is started once the lock is free");
    assert_eq!(world.runners.count(&second), 1);
    runner.shutdown().await;
    node.shutdown().await;
}

/// Review of 28 December, suspicion 12. The wait for the lock of the run before is a task in the daemon's memory: a daemon that dies
/// while it waits must be replaced by one that starts the run when the lock is free, not leave the worker "starting" for ever.
#[tokio::test(flavor = "multi_thread")]
async fn a_start_that_waited_for_the_lock_when_the_daemon_died_is_made_by_the_next_daemon() {
    let world = World::new("wish-lock-killed");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let runner = Runner::start(&world, "runner.db").await;
    let lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    runner
        .ends(&child, &run, words::domain::Ending::Killed, 1_000_001)
        .await;
    wait_for_event(&node, &child, "RunEnded", 1).await;
    quiet(&node).await;
    world.advance(FIRST_WAIT + Duration::from_secs(1));
    wait_for_event(&node, &child, "RunWished", 2).await;
    quiet(&node).await;
    let second = format!("{child}.2");
    assert_eq!(world.runners.count(&second), 0, "held");
    node.kill();
    let node = world.start().await;
    quiet(&node).await;
    assert_eq!(world.runners.count(&second), 0, "still held");
    drop(lock);
    tokio::time::timeout(Duration::from_secs(20), async {
        while world.runners.count(&second) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the next daemon starts the run once the lock is free");
    runner.shutdown().await;
    node.shutdown().await;
}
