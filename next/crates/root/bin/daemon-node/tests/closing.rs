//! Closing a worker that has children: refused while they are open, naming them; asked with its children it closes them all, the
//! deepest first; and a child that is started while the close runs does not slip through.

mod common;

use common::*;
use runner_wire::wire::OpenChild;
use runner_wire::{AskError, Refusal as WireRefusal, RunnerAsks as _};
use runner_wire_nats::NatsAsks;
use worker_ports::{CallId, PersonFailure, PersonKeeper as _, Refusal};

async fn quiet(node: &Node) {
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
}

/// No agent comes up: a child's run ends at once, so that a close has nothing to wait for.
fn no_agent_starts(world: &World) {
    world
        .runners
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);
}

fn closed(events: &[worker::domain::WorkerEvent]) -> bool {
    names(events).contains(&"WorkerClosed".to_owned())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_with_open_children_is_refused_and_they_are_named_and_nothing_is_closed() {
    let world = World::new("close-refused");
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let first = open_child(&world, &boss, "c1", "dev").await;
    let second = open_child(&world, &boss, "c2", "dev").await;
    let keeper = node.daemon().keeper();
    let worker = boss.clone();
    let refused = node
        .on(async move {
            keeper
                .close_worker(CallId::from("close"), worker.as_str().into())
                .await
        })
        .await;
    match refused {
        Err(PersonFailure::Refused(Refusal::HasOpenChildren { worker, children })) => {
            assert_eq!(worker, boss);
            assert_eq!(children, vec![first.clone(), second.clone()]);
        }
        other => panic!("{other:?}"),
    }
    quiet(&node).await;
    for worker in [&boss, &first, &second] {
        assert!(
            !closed(&worker_events(&node, worker).await),
            "{worker} was closed"
        );
    }
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_close_with_children_closes_them_all_the_deepest_first() {
    let world = World::new("close-family");
    no_agent_starts(&world);
    let node = world.start().await;
    let (person, _) = open_terminal(&node, "boss", "planner").await;
    let boss = open_child(&world, &person, "c0", "dev").await;
    let mid = open_child(&world, &boss, "c1", "dev").await;
    let leaf = open_child(&world, &mid, "c2", "dev").await;
    let other = open_child(&world, &boss, "c3", "dev").await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let worker = boss.clone();
    let done = node
        .on(async move {
            keeper
                .close_worker_with_children(CallId::from("close"), worker.as_str().into())
                .await
        })
        .await
        .expect("closed");
    let order: Vec<String> = done.children.iter().map(|c| c.worker.to_string()).collect();
    assert_eq!(order, vec![leaf.clone(), mid.clone(), other.clone()]);
    quiet(&node).await;
    for worker in [&boss, &mid, &leaf, &other] {
        assert!(
            closed(&worker_events(&node, worker).await),
            "{worker} is open"
        );
    }
    assert!(
        !closed(&worker_events(&node, &person).await),
        "the orchestrator above it stays"
    );
    node.shutdown().await;
}

/// A child whose start is in flight when the close takes its turn is in the list when the close looks, and is closed with the rest.
#[tokio::test(flavor = "multi_thread")]
async fn a_child_that_is_being_started_when_the_close_begins_is_closed_with_the_rest() {
    let world = World::new("close-race-open");
    no_agent_starts(&world);
    let node = world.start().await;
    let (person, _) = open_terminal(&node, "boss", "planner").await;
    let boss = open_child(&world, &person, "c0", "dev").await;
    quiet(&node).await;
    world.moments.hold("tree-made").expect("held");
    let asks = NatsAsks::new(world.nats().client().await, &boss);
    let opening = tokio::spawn(async move {
        asks.open_child(
            "late".to_owned(),
            OpenChild {
                role: "dev".to_owned(),
                task: "x".to_owned(),
                directory: String::new(),
            },
        )
        .await
    });
    world.moments.wait_held("tree-made", 1).expect("reached");
    let keeper = node.daemon().keeper();
    let worker = boss.clone();
    let closing = tokio::spawn(async move {
        keeper
            .close_worker_with_children(CallId::from("close"), worker.as_str().into())
            .await
    });
    world.moments.release("tree-made").expect("let go");
    let opened = opening.await.expect("a task").expect("the child opened");
    // The new child's run may not have come up when the close stops it: such a stop is sent to a run that nobody serves and WAITS (held,
    // angzarr d6363c09), so nothing is quiet; it is ended by force when its time is over.
    wait_for_any_event(&node, &opened.worker, &["StopWished", "WorkerStopped"]).await;
    world.advance(STOP_WAIT + std::time::Duration::from_secs(1));
    let done = closing.await.expect("a task").expect("closed");
    let order: Vec<String> = done.children.iter().map(|c| c.worker.to_string()).collect();
    assert_eq!(order, vec![opened.worker.clone()]);
    wait_for_event(&node, &opened.worker, "WorkerClosed", 1).await;
    wait_for_event(&node, &boss, "WorkerClosed", 1).await;
    assert!(closed(&worker_events(&node, &opened.worker).await));
    assert!(closed(&worker_events(&node, &boss).await));
    node.shutdown().await;
}

/// A child that is asked for after the close has begun is refused: the orchestrator is closed.
#[tokio::test(flavor = "multi_thread")]
async fn a_child_that_is_started_after_the_close_is_refused() {
    let world = World::new("close-race-after");
    no_agent_starts(&world);
    let node = world.start().await;
    let (person, _) = open_terminal(&node, "boss", "planner").await;
    let boss = open_child(&world, &person, "c0", "dev").await;
    quiet(&node).await;
    let keeper = node.daemon().keeper();
    let worker = boss.clone();
    node.on(async move {
        keeper
            .close_worker(CallId::from("close"), worker.as_str().into())
            .await
    })
    .await
    .expect("closed");
    let asks = NatsAsks::new(world.nats().client().await, &boss);
    let refused = asks
        .open_child(
            "late".to_owned(),
            OpenChild {
                role: "dev".to_owned(),
                task: "x".to_owned(),
                directory: String::new(),
            },
        )
        .await;
    assert!(
        matches!(
            refused,
            Err(AskError::Refused(WireRefusal::WorkerClosed { .. }))
        ),
        "{refused:?}"
    );
    node.shutdown().await;
}

/// A worktree that cannot be taken back does not make the close fail: the worker is closed, and the answer says where the folder is,
/// and why it is not removed.
#[tokio::test(flavor = "multi_thread")]
async fn a_worktree_that_cannot_be_removed_is_said_with_the_folder_and_the_reason() {
    for refused in [false, true] {
        let world = World::new(if refused {
            "close-refused-tree"
        } else {
            "close-failed-tree"
        });
        no_agent_starts(&world);
        let flag = if refused {
            &world.trees.close_refused
        } else {
            &world.trees.close_fails
        };
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
        let node = world.start().await;
        let (person, _) = open_terminal(&node, "boss", "planner").await;
        let child = open_child(&world, &person, "c1", "dev").await;
        let leaf = open_child(&world, &child, "c2", "dev").await;
        quiet(&node).await;
        let keeper = node.daemon().keeper();
        let worker = child.clone();
        let done = node
            .on(async move {
                keeper
                    .close_worker_with_children(CallId::from("close"), worker.as_str().into())
                    .await
            })
            .await
            .expect("the worker is closed all the same");
        let top = done.not_removed.expect("the top says its worktree stays");
        assert!(top.folder.ends_with(&child), "{top:?}");
        assert!(
            top.why.contains(if refused {
                "a lock holds it"
            } else {
                "no right to remove it"
            }),
            "{}",
            top.why
        );
        let below = &done.children[0];
        assert_eq!(below.worker.as_str(), leaf);
        assert!(below.not_removed.is_some(), "each child says it too");
        assert!(closed(&worker_events(&node, &child).await));
        node.shutdown().await;
    }
}

/// The daemon dies in the middle of a close with children, after the deepest child was closed: the next daemon, given the command
/// again under the same call, closes what is still open and the worker, and nothing twice.
#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_dies_in_a_close_with_children_is_followed_by_one_that_finishes_it_once() {
    let world = World::new("close-dies");
    no_agent_starts(&world);
    let node = world.start().await;
    let (person, _) = open_terminal(&node, "boss", "planner").await;
    let boss = open_child(&world, &person, "c0", "dev").await;
    let mid = open_child(&world, &boss, "c1", "dev").await;
    let other = open_child(&world, &boss, "c2", "dev").await;
    let leaf = open_child(&world, &mid, "c3", "dev").await;
    quiet(&node).await;
    world.moments.hold("close-child-closed").expect("held");
    let keeper = node.daemon().keeper();
    let worker = boss.clone();
    let _first = tokio::spawn(async move {
        keeper
            .close_worker_with_children(CallId::from("close"), worker.as_str().into())
            .await
    });
    // The leaf is closed, and the daemon is held there: it dies with the rest of the family open.
    world
        .moments
        .wait_held("close-child-closed", 1)
        .expect("reached");
    node.kill();
    let node = world.start().await;
    // What the dead daemon was held at is let go: it is no daemon any more, and the next one is not held there.
    world.moments.release("close-child-closed").expect("let go");
    quiet(&node).await;
    assert!(closed(&worker_events(&node, &leaf).await));
    assert!(!closed(&worker_events(&node, &mid).await));
    assert!(!closed(&worker_events(&node, &boss).await));
    let keeper = node.daemon().keeper();
    let worker = boss.clone();
    let done = node
        .on(async move {
            keeper
                .close_worker_with_children(CallId::from("close"), worker.as_str().into())
                .await
        })
        .await
        .expect("the command given again closes the rest");
    let order: Vec<String> = done.children.iter().map(|c| c.worker.to_string()).collect();
    assert_eq!(
        order,
        vec![leaf.clone(), mid.clone(), other.clone()],
        "the answer names the leaf that the first try closed, which is not closed twice"
    );
    quiet(&node).await;
    for worker in [&boss, &mid, &other, &leaf] {
        let events = worker_events(&node, worker).await;
        assert_eq!(
            names(&events)
                .iter()
                .filter(|n| *n == "WorkerClosed")
                .count(),
            1,
            "{worker} is closed once: {:?}",
            names(&events)
        );
    }
    node.shutdown().await;
}

/// Waits until a process is held at a moment, and says so when none comes: a close that never waits for the run of a child does
/// not reach the moment, and the test fails instead of hanging.
async fn held_at(world: &World, moment: &'static str) {
    let moments = world.moments.clone();
    let held = tokio::task::spawn_blocking(move || moments.wait_held(moment, 1));
    tokio::time::timeout(std::time::Duration::from_secs(20), held)
        .await
        .unwrap_or_else(|_| panic!("the close never waited at {moment}"))
        .expect("a task")
        .expect("held");
}

/// A mother is closed after the run of each child has ended: what the child writes in its grace is written in a folder that is there,
/// and its agent does not stand in a folder that is gone (finding 3 of the review of 28 December).
#[tokio::test(flavor = "multi_thread")]
async fn a_mother_is_closed_only_after_the_run_of_each_child_has_ended() {
    let world = World::new("close-waits-for-child");
    let node = world.start().await;
    let (person, _) = open_terminal(&node, "boss", "planner").await;
    let boss = open_child(&world, &person, "c0", "dev").await;
    let leaf = open_child(&world, &boss, "c1", "dev").await;
    // The leaf's run takes the stop that its close asks, and does not end until the test lets it.
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&format!("{leaf}.1")).await;
    // The mother has no run that lives; the child's runs on. The runners are started (the reactors are quiet) before one is made to
    // exit: an exit before its start is no exit.
    quiet(&node).await;
    world.runners.exit(&format!("{boss}.1"));
    wait_for_event(&node, &boss, "RunEnded", 1).await;
    quiet(&node).await;
    world.moments.hold("close-waits-for-child").expect("held");
    let keeper = node.daemon().keeper();
    let worker = boss.clone();
    let closing = tokio::spawn(async move {
        keeper
            .close_worker_with_children(CallId::from("close"), worker.as_str().into())
            .await
    });
    held_at(&world, "close-waits-for-child").await;
    let names_of = |events: &[worker::domain::WorkerEvent]| names(events);
    assert!(
        names_of(&worker_events(&node, &leaf).await).contains(&"CloseAsked".to_owned()),
        "the child was asked to close"
    );
    assert!(
        !names_of(&worker_events(&node, &boss).await).contains(&"WorkerClosed".to_owned()),
        "the mother stays open while the child's run lives"
    );
    world
        .moments
        .release("close-waits-for-child")
        .expect("let go");
    world.runners.exit(&format!("{leaf}.1"));
    let done = closing.await.expect("a task").expect("closed");
    assert_eq!(done.children.len(), 1);
    quiet(&node).await;
    assert!(closed(&worker_events(&node, &leaf).await));
    assert!(closed(&worker_events(&node, &boss).await));
    runner.shutdown().await;
    node.shutdown().await;
}

/// The wait is bounded by the stop's own force: past it the mother stays open, and the answer says which child still runs.
#[tokio::test(flavor = "multi_thread")]
async fn a_mother_stays_open_when_the_run_of_a_child_cannot_be_ended_and_the_answer_names_the_child(
) {
    let world = World::new("close-child-stuck");
    let node = world.start().await;
    let (person, _) = open_terminal(&node, "boss", "planner").await;
    let boss = open_child(&world, &person, "c0", "dev").await;
    let leaf = open_child(&world, &boss, "c1", "dev").await;
    // The runners are started (the reactors are quiet) before one is made to exit: an exit before its start is no exit.
    quiet(&node).await;
    world.runners.exit(&format!("{boss}.1"));
    wait_for_event(&node, &boss, "RunEnded", 1).await;
    let run = format!("{leaf}.1");
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&run).await;
    let runner_pid = pid();
    world.ending.holds(runner_pid, world.take(&leaf));
    runner.connected(&leaf, &run, runner_pid).await;
    runner.begin(&leaf, &run).await;
    quiet(&node).await;
    world
        .ending
        .fail_end
        .store(true, std::sync::atomic::Ordering::SeqCst);
    world.moments.hold("close-waits-for-child").expect("held");
    let keeper = node.daemon().keeper();
    let worker = boss.clone();
    let closing = tokio::spawn(async move {
        keeper
            .close_worker_with_children(CallId::from("close"), worker.as_str().into())
            .await
    });
    held_at(&world, "close-waits-for-child").await;
    world.advance(STOP_WAIT + std::time::Duration::from_secs(1));
    world
        .moments
        .release("close-waits-for-child")
        .expect("let go");
    let refused = closing.await.expect("a task");
    match refused {
        Err(worker_ports::PersonFailure::Unavailable(why)) => {
            assert!(why.to_string().contains(&leaf), "{why}");
        }
        other => panic!("{other:?}"),
    }
    quiet(&node).await;
    assert!(
        !closed(&worker_events(&node, &boss).await),
        "the mother stays open"
    );
    runner.shutdown().await;
    node.shutdown().await;
}
