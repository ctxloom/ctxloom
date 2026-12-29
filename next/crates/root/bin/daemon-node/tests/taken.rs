//! A stop or a clear is answered when the run has taken it, and that is a fact of the run, told to the worker (`RecordStopTaken`,
//! `RecordClearTaken`): the daemon waits for the fact, not for the answer of a command that it sent to the run. Without the fact, the
//! answer comes at the run's end, or when the time of ctxloom's clock is over. Rules: RUN-STOP-001, RUN-FEED-009.

mod common;

use common::*;
use daemon_app::core::CLEAR_WAIT;
use worker_ports::{CallId, PersonKeeper as _};

async fn quiet(node: &Node) {
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
}

fn worker_root_of(worker: &str) -> worker::domain::WorkerRoot {
    daemon_app::shop::root(worker)
}

/// A child whose run lives in a scripted runner that listens for it: the daemon, the child, its run and the runner.
async fn child_with_a_run(world: &World) -> (Node, String, String, Runner, worker_ports::Held) {
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let mut runner = Runner::start(world, "runner.db").await;
    runner.listen_silently(&run).await;
    let lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    runner.begin(&child, &run).await;
    quiet(&node).await;
    (node, child, run, runner, lock)
}

/// What the runner's policy sends when its run recorded that a stop was asked.
async fn stop_taken(runner: &Runner, child: &str, run: &str) {
    let told = runner
        .worker()
        .record_stop_taken(worker_root_of(child))
        .run(run)
        .at(angzarr_embedded::Timestamp::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000))
        .send(&fact_id(&format!("stop-taken-{run}")), LIMIT)
        .await;
    assert!(told.is_ok(), "{told:?}");
}

async fn clear_taken(runner: &Runner, child: &str, run: &str) {
    let told = runner
        .worker()
        .record_clear_taken(worker_root_of(child))
        .run(run)
        .at(angzarr_embedded::Timestamp::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000))
        .send(&fact_id(&format!("clear-taken-{run}")), LIMIT)
        .await;
    assert!(told.is_ok(), "{told:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_is_answered_when_the_run_has_told_that_it_took_it_and_not_before() {
    let world = World::new("taken-stop");
    let (node, child, run, runner, _lock) = child_with_a_run(&world).await;
    let keeper = node.daemon().keeper();
    let asking = tokio::spawn({
        let worker = child.clone();
        async move {
            keeper
                .stop_worker(CallId::from("stop"), worker.as_str().into())
                .await
        }
    });
    // The run has recorded the stop, and has not told the worker: nothing is answered.
    runner.until_event(&run, "StopAsked").await;
    quiet(&node).await;
    assert!(
        !asking.is_finished(),
        "answered before the run told that it took the stop"
    );
    stop_taken(&runner, &child, &run).await;
    let stopped = asking.await.expect("a task").expect("answered");
    assert!(stopped.had_run);
    runner.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clear_is_answered_when_the_run_has_told_that_it_took_it_and_not_before() {
    let world = World::new("taken-clear");
    let (node, child, run, runner, _lock) = child_with_a_run(&world).await;
    let keeper = node.daemon().keeper();
    let asking = tokio::spawn({
        let worker = child.clone();
        async move {
            keeper
                .clear_worker(CallId::from("clear"), worker.as_str().into())
                .await
        }
    });
    runner.until_event(&run, "ClearAsked").await;
    quiet(&node).await;
    assert!(
        !asking.is_finished(),
        "answered before the run told that it took the clear"
    );
    clear_taken(&runner, &child, &run).await;
    let cleared = asking.await.expect("a task").expect("answered");
    assert!(
        cleared.had_run && !cleared.waits,
        "the clear was taken: {cleared:?}"
    );
    runner.shutdown().await;
    node.shutdown().await;
}

/// A runner that was killed between the run's record and its fact tells nothing: the stop is answered when the time of ctxloom's clock is
/// over, and the run is stopped once all the same (its stop is the worker's, and its force ends it).
#[tokio::test(flavor = "multi_thread")]
async fn a_stop_that_the_run_never_tells_of_is_answered_when_the_wait_is_over() {
    let world = World::new("taken-stop-never");
    let (node, child, run, runner, _lock) = child_with_a_run(&world).await;
    let keeper = node.daemon().keeper();
    let asking = tokio::spawn({
        let worker = child.clone();
        async move {
            keeper
                .stop_worker(CallId::from("stop"), worker.as_str().into())
                .await
        }
    });
    runner.until_event(&run, "StopAsked").await;
    world.pass(CLEAR_WAIT).await;
    let stopped = asking.await.expect("a task").expect("answered");
    assert!(stopped.had_run);
    let stops = runner
        .run_events(&run)
        .await
        .iter()
        .filter(|e| *e == "StopAsked")
        .count();
    assert_eq!(stops, 1, "the run was stopped once");
    runner.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clear_that_the_run_never_tells_of_is_answered_as_not_confirmed_when_the_wait_is_over() {
    let world = World::new("taken-clear-never");
    let (node, child, run, runner, _lock) = child_with_a_run(&world).await;
    let keeper = node.daemon().keeper();
    let asking = tokio::spawn({
        let worker = child.clone();
        async move {
            keeper
                .clear_worker(CallId::from("clear"), worker.as_str().into())
                .await
        }
    });
    runner.until_event(&run, "ClearAsked").await;
    world.pass(CLEAR_WAIT).await;
    let cleared = asking.await.expect("a task").expect("answered");
    assert!(cleared.had_run && cleared.waits, "{cleared:?}");
    runner.shutdown().await;
    node.shutdown().await;
}

/// The end of the run answers what waited for its fact: a stop that took the run's life is taken.
#[tokio::test(flavor = "multi_thread")]
async fn the_end_of_the_run_answers_a_stop_that_waits_for_its_fact() {
    let world = World::new("taken-stop-ends");
    let (node, child, run, runner, _lock) = child_with_a_run(&world).await;
    let keeper = node.daemon().keeper();
    let asking = tokio::spawn({
        let worker = child.clone();
        async move {
            keeper
                .stop_worker(CallId::from("stop"), worker.as_str().into())
                .await
        }
    });
    runner.until_event(&run, "StopAsked").await;
    runner
        .ends(&child, &run, words::domain::Ending::Stopped, 1_000_000)
        .await;
    asking.await.expect("a task").expect("answered");
    runner.shutdown().await;
    node.shutdown().await;
}

/// The fact that is told twice records once, and what is told for the run of an older stop is no answer to this one.
#[tokio::test(flavor = "multi_thread")]
async fn a_fact_told_twice_or_for_a_run_that_was_not_stopped_changes_nothing() {
    let world = World::new("taken-twice");
    let (node, child, run, runner, _lock) = child_with_a_run(&world).await;
    let before = worker_events(&node, &child).await.len();
    // No stop was wished: the fact records nothing.
    stop_taken(&runner, &child, &run).await;
    assert_eq!(worker_events(&node, &child).await.len(), before);
    let keeper = node.daemon().keeper();
    let asking = tokio::spawn({
        let worker = child.clone();
        async move {
            keeper
                .stop_worker(CallId::from("stop"), worker.as_str().into())
                .await
        }
    });
    runner.until_event(&run, "StopAsked").await;
    stop_taken(&runner, &child, &run).await;
    asking.await.expect("a task").expect("answered");
    quiet(&node).await;
    let events = worker_events(&node, &child).await;
    let taken = events
        .iter()
        .filter(|e| matches!(e, worker::domain::WorkerEvent::StopTaken(_)))
        .count();
    assert_eq!(taken, 1);
    runner.shutdown().await;
    node.shutdown().await;
}
