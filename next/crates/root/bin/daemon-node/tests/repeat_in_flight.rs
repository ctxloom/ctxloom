//! A call that is asked twice at the same moment is one call: the second waits for the first, and what the first does to a worktree is
//! done before the second looks. Otherwise the first's cleanup of its tree could take away the tree that the second has just made at the
//! same place (a worker's name is written down for the call, so both would make the tree of one name).

mod common;

use std::sync::atomic::Ordering;
use std::time::Duration;

use common::*;
use runner_wire::wire::OpenChild;
use runner_wire::RunnerAsks as _;

#[tokio::test(flavor = "multi_thread")]
async fn a_second_ask_of_a_call_that_is_in_flight_waits_and_makes_no_tree_beside_the_first() {
    let world = World::new("repeat-in-flight");
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let asks = std::sync::Arc::new(world.asks(&boss).await);
    let ask = || OpenChild {
        role: "bold".to_owned(),
        task: "x".to_owned(),
        directory: String::new(),
    };
    world.moments.hold("tree-made").expect("held");
    let moments = world.moments.clone();
    let first_there = tokio::task::spawn_blocking(move || moments.wait_held("tree-made", 1));
    let first = tokio::spawn({
        let asks = std::sync::Arc::clone(&asks);
        async move { asks.open_child("same-call".to_owned(), ask()).await }
    });
    first_there
        .await
        .expect("a task")
        .expect("the first made its tree");
    let second = tokio::spawn({
        let asks = std::sync::Arc::clone(&asks);
        async move { asks.open_child("same-call".to_owned(), ask()).await }
    });
    // The first is held with its tree made. The second is given a moment of real time to make its own: it must not.
    let beside = tokio::time::timeout(Duration::from_secs(2), async {
        while world.trees.make_calls.load(Ordering::SeqCst) < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    assert!(
        beside.is_err(),
        "the second ask made a tree while the first's was made"
    );
    world.moments.release("tree-made").expect("let go");
    let _ = first.await.expect("a task");
    let _ = second.await.expect("a task");
    node.shutdown().await;
}
