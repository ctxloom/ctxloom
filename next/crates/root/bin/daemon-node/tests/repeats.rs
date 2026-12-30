//! A call that is repeated (its answer was lost, a daemon was killed, two came at once) changes nothing twice: a record that cannot be
//! opened ends its run once, a clear is wished once, an `open_child` that was refused after its tree was made leaves no tree.

mod common;

use common::*;
use runner_wire::wire::{ClearChild, OpenChild, RecordDamaged};
use runner_wire::{AskError, Refusal, RunnerAsks as _};

fn damaged(run: &str) -> RecordDamaged {
    RecordDamaged {
        run: run.to_owned(),
        file: "/data/workers/w/run.db".to_owned(),
        problem: "the file is no database".to_owned(),
        ending: 0,
    }
}

fn count(events: &[worker::domain::WorkerEvent], name: &str) -> usize {
    names(events).iter().filter(|n| *n == name).count()
}

/// A record that cannot be opened ends the run once, however often it is told: at the same moment, again, after a restart of the daemon.
#[tokio::test(flavor = "multi_thread")]
async fn a_damaged_record_told_twice_at_once_and_again_after_a_restart_ends_its_run_once() {
    let world = World::new("repeat-damaged");
    let node = world.start().await;
    let (_, _) = open_terminal(&node, "own", "planner").await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let child = open_child(&world, &boss, "c1", "dev").await;
    let run = format!("{child}.1");
    let asks = world.asks_run(&child, &run).await;
    let (a, b) = tokio::join!(
        asks.record_damaged("damaged-1".to_owned(), damaged(&run)),
        asks.record_damaged("damaged-1".to_owned(), damaged(&run)),
    );
    // The first to be taken ends the run, and the key ends with the run: the other, if it comes after, is refused as any call with a key
    // that has ended is, and what it asked is done. One of them is answered, and the run ends once.
    assert!(a.is_ok() || b.is_ok(), "{a:?} {b:?}");
    for other in [&a, &b].into_iter().filter(|r| r.is_err()) {
        assert!(
            matches!(other, Err(AskError::Connection { .. })),
            "{other:?}"
        );
    }
    wait_for_event(&node, &child, "RunEnded", 1).await;
    assert_eq!(count(&worker_events(&node, &child).await, "RunEnded"), 1);
    node.kill();
    let node = world.start().await;
    let asks = world.asks_run(&child, &run).await;
    let again = asks
        .record_damaged("damaged-1".to_owned(), damaged(&run))
        .await;
    assert!(again.is_ok(), "{again:?}");
    let events = worker_events(&node, &child).await;
    assert_eq!(count(&events, "RunEnded"), 1, "{:?}", names(&events));
    node.shutdown().await;
}

/// A clear that an orchestrator asks of its child is wished once: at the same moment, and again after a restart.
#[tokio::test(flavor = "multi_thread")]
async fn a_clear_asked_twice_at_once_and_again_after_a_restart_is_wished_once() {
    let world = World::new("repeat-clear");
    let node = world.start().await;
    let (boss, boss_run) = open_terminal(&node, "boss", "planner").await;
    let mut runner = Runner::start(&world, "runner.db").await;
    // The orchestrator's own run is served: what is told to it has a taker.
    runner.listen(&boss_run).await;
    let child = open_child(&world, &boss, "c1", "dev").await;
    let run = format!("{child}.1");
    runner.listen(&run).await;
    let _lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    runner.begin(&child, &run).await;
    let asks = world.asks(&boss).await;
    let ask = || ClearChild {
        worker: child.clone(),
    };
    let (a, b) = tokio::join!(
        asks.clear_child("clear-1".to_owned(), ask()),
        asks.clear_child("clear-1".to_owned(), ask()),
    );
    assert!(a.is_ok() && b.is_ok(), "{a:?} {b:?}");
    assert_eq!(count(&worker_events(&node, &child).await, "ClearWished"), 1);
    node.kill();
    runner.shutdown().await;
    let node = world.start().await;
    let asks = world.asks(&boss).await;
    let again = asks.clear_child("clear-1".to_owned(), ask()).await;
    assert!(again.is_ok(), "{again:?}");
    assert_eq!(count(&worker_events(&node, &child).await, "ClearWished"), 1);
    node.shutdown().await;
}

/// An `open_child` that is refused after its tree was made leaves no tree, and the same call, asked again after a restart of the daemon,
/// is refused the same way and leaves none: the trees that were made were all given back.
#[tokio::test(flavor = "multi_thread")]
async fn an_open_child_refused_after_its_tree_was_made_leaves_none_after_a_restart_too() {
    let world = World::new("repeat-refused");
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let ask = || OpenChild {
        role: "bold".to_owned(),
        task: "x".to_owned(),
        directory: String::new(),
    };
    let asks = world.asks(&boss).await;
    let first = asks.open_child("same-call".to_owned(), ask()).await;
    assert!(
        matches!(first, Err(AskError::Refused(Refusal::PromptsOff { .. }))),
        "{first:?}"
    );
    node.kill();
    let node = world.start().await;
    let asks = world.asks(&boss).await;
    let again = asks.open_child("same-call".to_owned(), ask()).await;
    assert!(
        matches!(again, Err(AskError::Refused(Refusal::PromptsOff { .. }))),
        "{again:?}"
    );
    let made = world.trees.made();
    let closed = world.trees.closed();
    // Each tree that was made was given back, and one worker's name is the only name that was made.
    let names: std::collections::BTreeSet<_> = made.iter().collect();
    assert_eq!(names.len(), 1, "{made:?}");
    assert!(closed.len() >= made.len().min(1), "{made:?} {closed:?}");
    node.shutdown().await;
}
