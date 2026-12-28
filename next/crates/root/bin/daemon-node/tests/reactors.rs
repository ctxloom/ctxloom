//! The reactors, each only starting work: a child's runner is started once; a runner whose lock is freed without a report is
//! gone; a stop that is not confirmed ends the runner and then the agent; a worker that is closed gives its tree back.

mod common;

use std::time::Duration;

use common::*;
use engine_ports::Leftover;
use worker_ports::{CallId, PersonKeeper as _};

async fn quiet(node: &Node) {
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_childs_run_starts_its_runner_once_and_a_terminals_is_left_to_the_person() {
    let world = World::new("starts");
    let node = world.start().await;
    let (planner, first) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    quiet(&node).await;
    assert_eq!(
        world.runners.started(),
        [(child.clone(), format!("{child}.1"))]
    );
    assert_eq!(
        world.runners.count(&first),
        0,
        "the person's own process is the runner of a terminal"
    );
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_could_not_be_started_is_the_end_of_its_run() {
    let world = World::new("could-not-start");
    world
        .runners
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    quiet(&node).await;
    let events = names(&worker_events(&node, &child).await);
    assert!(events.contains(&"RunEnded".to_owned()), "{events:?}");
    assert!(
        events.contains(&"RestartDue".to_owned()),
        "a child that did not start is tried again: {events:?}"
    );
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_exits_before_it_reported_itself_is_gone() {
    let world = World::new("exits-first");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    quiet(&node).await;
    assert!(!names(&worker_events(&node, &child).await).contains(&"RunEnded".to_owned()));
    world.runners.exit(&format!("{child}.1"));
    wait_for_event(&node, &child, "RunEnded", 1).await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_ends_without_a_report_is_seen_by_its_lock_and_the_next_run_is_wished() {
    let world = World::new("lock-freed");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let runner = Runner::start(&world, "runner.db").await;
    let lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    quiet(&node).await;
    assert!(
        !names(&worker_events(&node, &child).await).contains(&"RunEnded".to_owned()),
        "the lock is held"
    );
    // The runner is killed: the system lets go of its lock.
    drop(lock);
    wait_for_event(&node, &child, "RunEnded", 1).await;
    // A child that was waiting for its task was cut off: it starts again after the first wait, and the clock says when.
    world.advance(FIRST_WAIT + Duration::from_secs(1));
    wait_for_event(&node, &child, "RunWished", 2).await;
    quiet(&node).await;
    assert_eq!(world.runners.count(&format!("{child}.2")), 1);
    runner.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runner_that_ended_and_said_so_is_not_a_gone_one_when_its_lock_is_free() {
    let world = World::new("said-so");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let runner = Runner::start(&world, "runner.db").await;
    let lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    runner
        .ends(&child, &run, words::domain::Ending::Exited, 1_000_000)
        .await;
    quiet(&node).await;
    drop(lock);
    // The lock is free now: the watcher wakes, and finds that the end was recorded. Nothing is recorded twice.
    quiet(&node).await;
    // Another runner takes the lock for the next run: it is not a gone one either.
    let next = world.take(&child);
    quiet(&node).await;
    let ended = names(&worker_events(&node, &child).await)
        .iter()
        .filter(|n| *n == "RunEnded")
        .count();
    assert_eq!(ended, 1);
    drop(next);
    runner.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_that_is_not_confirmed_ends_the_runner_and_then_the_agent_left_behind() {
    let world = World::new("end-by-force");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&run).await;
    let (runner_pid, agent_pid) = (pid(), pid());
    // The runner's process holds its lock until it is ended; its agent is a file in the worker's home.
    world.ending.holds(runner_pid, world.take(&child));
    world.running.0.lock().unwrap().push(Leftover {
        pid: agent_pid,
        started: "then".to_owned(),
        place: String::new(),
    });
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
    // The runner got the stop and did nothing about it. The time is over.
    assert!(world.ending.ended().is_empty());
    world.advance(STOP_WAIT + Duration::from_secs(1));
    wait_for_event(&node, &child, "StopOverdue", 1).await;
    wait_for_event(&node, &child, "RunEnded", 1).await;
    assert_eq!(
        world.ending.ended(),
        [runner_pid, agent_pid],
        "the runner, then the agent as a leftover"
    );
    let events = names(&worker_events(&node, &child).await);
    assert!(
        !events.contains(&"RestartDue".to_owned()),
        "a stop is on purpose: {events:?}"
    );
    runner.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_worker_gives_its_worktree_back_only_when_everything_in_it_is_committed() {
    for unsaved in [false, true] {
        let world = World::new(if unsaved {
            "close-unsaved"
        } else {
            "close-clean"
        });
        world
            .trees
            .unsaved
            .store(unsaved, std::sync::atomic::Ordering::SeqCst);
        let node = world.start().await;
        let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
        let child = open_child(&world, &planner, "c1", "dev").await;
        quiet(&node).await;
        assert_eq!(
            world.trees.made(),
            std::slice::from_ref(&child),
            "made by the request, before the worker was opened"
        );
        let keeper = node.daemon().keeper();
        let worker = child.clone();
        // No run lives (its runner never connected and exits): the close is final at once.
        world.runners.exit(&format!("{child}.1"));
        let closed = node
            .on(async move {
                keeper
                    .close_worker(CallId::from("close"), worker.as_str().into())
                    .await
            })
            .await
            .expect("closed");
        quiet(&node).await;
        assert_eq!(closed.kept_worktree.is_some(), unsaved, "{closed:?}");
        assert!(
            world.trees.closed().contains(&child),
            "the reactor asked the tree to go"
        );
        node.shutdown().await;
    }
}
