//! A child that is given up: its orchestrator is told once, in a message, beside the person's inbox entry; a daemon that was killed
//! and comes back does not tell it again.

mod common;

use std::time::Duration;

use common::*;

async fn quiet(node: &Node) {
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
}

/// The messages that ctxloom itself gave `worker` and that say a child was given up.
async fn notices(node: &Node, worker: &str) -> Vec<String> {
    worker_events(node, worker)
        .await
        .iter()
        .filter_map(|e| match e {
            worker::domain::WorkerEvent::MessageAccepted(m) if m.text.from == "ctxloom" => {
                Some(m.text.text.clone())
            }
            _ => None,
        })
        .filter(|t| t.contains("given up"))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn an_orchestrator_is_told_once_that_its_child_was_given_up_and_a_restart_does_not_tell_it_again(
) {
    let world = World::new("given-up-notice");
    let node = world.start().await;
    let (boss, boss_run) = open_terminal(&node, "boss", "planner").await;
    let child = open_child(&world, &boss, "c1", "dev").await;
    let run = format!("{child}.1");
    let mut runner = Runner::start(&world, "runner.db").await;
    // The orchestrator's run is served: what is told to it is posted, and not left waiting (angzarr d6363c09).
    runner.listen(&boss_run).await;
    let lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    drop(lock);
    wait_for_event(&node, &child, "RunEnded", 1).await;
    quiet(&node).await;
    assert!(
        notices(&node, &boss).await.is_empty(),
        "not before it is given up"
    );
    // The restart after the first wait, whose agent crashes after the time to give up has passed: no try is left to wait for.
    world.advance(FIRST_WAIT + Duration::from_secs(1));
    wait_for_event(&node, &child, "RunWished", 2).await;
    let second = format!("{child}.2");
    let lock = world.take(&child);
    runner.connected(&child, &second, pid()).await;
    world.advance(Duration::from_secs(3601));
    drop(lock);
    wait_for_event(&node, &child, "RunEnded", 2).await;
    wait_for_event(&node, &child, "WorkerGivenUp", 1).await;
    quiet(&node).await;
    let told = notices(&node, &boss).await;
    assert_eq!(told.len(), 1, "{told:?}");
    for part in [child.as_str(), "kept crashing", "1h"] {
        assert!(told[0].contains(part), "{part} is missing: {}", told[0]);
    }
    node.kill();
    let node = world.start().await;
    quiet(&node).await;
    assert_eq!(
        notices(&node, &boss).await.len(),
        1,
        "once, also after a restart"
    );
    runner.shutdown().await;
    node.shutdown().await;
}
