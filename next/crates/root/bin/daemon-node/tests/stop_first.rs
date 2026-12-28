//! A stop that the command or the orchestrator's tool answers has been taken by the run: nothing that happens after the answer (a turn
//! that ends, a message that waits) can overtake it. Rule: RUN-STOP-001 ("a stop is Alice's last word, so nothing may stand in front
//! of it"). The same as `clear_first`, for a stop.

mod common;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use common::*;
use run::domain::RunRoot;
use runner_wire::wire::{CloseChild, SendMessage, StopChild};
use runner_wire::RunnerAsks as _;
use runner_wire_nats::NatsAsks;
use worker_ports::{CallId, PersonKeeper as _};
use worker_rules::run_root;

fn root_of(run: &str) -> RunRoot {
    RunRoot::of(Uuid::from_bytes(run_root(run)))
}

async fn quiet(node: &Node) {
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
}

/// Who asks for the stop.
#[derive(Clone, Copy)]
enum By {
    Person,
    Tool,
}

/// The stop is held on its way from the worker's record to the run (the reactor that asks it), the answer comes, and then the turn
/// ends: the message that waits must not be handed to the agent that is being stopped.
async fn a_turn_that_ends_after_the_stop_was_answered(by: By) {
    let world = World::new(match by {
        By::Person => "stop-first-person",
        By::Tool => "stop-first-tool",
    });
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&run).await;
    let _lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    runner.begin(&child, &run).await;
    let root = root_of(&run);
    runner
        .run()
        .record_agent_started(root.clone())
        .conversation("conversation-1")
        .pid(pid())
        .process_started("t")
        .send(&fact_id("agent-started"), LIMIT)
        .await
        .expect("started");
    runner
        .run()
        .record_ready_for_hand_over(root.clone())
        .send(&fact_id("ready"), LIMIT)
        .await
        .expect("ready");
    runner
        .run()
        .record_turn_started(root.clone())
        .messages(Vec::new())
        .send(&fact_id("turn"), LIMIT)
        .await
        .expect("a turn");
    // A message waits for the turn that runs.
    NatsAsks::new(world.nats().client().await, &planner)
        .send_message(
            "m1".to_owned(),
            SendMessage {
                to: child.clone(),
                text: "now the docs".to_owned(),
                way: 1,
            },
        )
        .await
        .expect("sent");
    quiet(&node).await;
    world.moments.hold("daemon-stop-on-its-way").expect("held");
    let moments = world.moments.clone();
    let on_its_way =
        tokio::task::spawn_blocking(move || moments.wait_held("daemon-stop-on-its-way", 1));
    match by {
        By::Person => {
            let keeper = node.daemon().keeper();
            let worker = child.clone();
            node.on(async move {
                keeper
                    .stop_worker(CallId::from("stop"), worker.as_str().into())
                    .await
            })
            .await
            .expect("answered");
        }
        By::Tool => {
            NatsAsks::new(world.nats().client().await, &planner)
                .stop_child(
                    "stop".to_owned(),
                    StopChild {
                        worker: child.clone(),
                    },
                )
                .await
                .expect("answered");
        }
    }
    // The stop is held on its way; the agent lets go of its turn before the stop has come to the run by the way that is held.
    on_its_way.await.expect("a task").expect("reached");
    runner
        .run()
        .record_turn_ended(root)
        .messages(Vec::new())
        .how(words::domain::TurnEnd::Answered)
        .text("done")
        .goes_on(false)
        .send(&fact_id("turn-ended"), LIMIT)
        .await
        .expect("turn ended");
    world
        .moments
        .release("daemon-stop-on-its-way")
        .expect("let go");
    quiet(&node).await;
    let events = runner.run_events(&run).await;
    let ended = events
        .iter()
        .position(|e| e == "TurnEnded")
        .expect("the turn ended");
    assert!(
        !events[ended..].contains(&"MessageHandedOver".to_owned()),
        "a message went to the agent that was being stopped: {events:?}"
    );
    runner.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_ends_after_the_persons_stop_was_answered_hands_nothing_to_the_agent_that_is_stopping(
) {
    a_turn_that_ends_after_the_stop_was_answered(By::Person).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_ends_after_the_tools_stop_was_answered_hands_nothing_to_the_agent_that_is_stopping(
) {
    a_turn_that_ends_after_the_stop_was_answered(By::Tool).await;
}

/// A close by the orchestrator's tool answers when the run of the closed worker has ended, as the person's does: told "closed" while
/// the agent still works, it would be told nothing of the worktree that is kept (the folder is judged when the run is over), and could
/// go on to use the folder under an agent that still writes. The stop is held on its way, so that the run cannot have ended when the
/// answer is made.
#[tokio::test(flavor = "multi_thread")]
async fn a_close_by_the_tool_is_answered_when_the_run_of_the_child_has_ended_and_tells_what_is_kept(
) {
    let world = World::new("close-first");
    world
        .trees
        .unsaved
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&run).await;
    let _lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    runner.begin(&child, &run).await;
    quiet(&node).await;
    world.moments.hold("daemon-stop-on-its-way").expect("held");
    let moments = world.moments.clone();
    let on_its_way =
        tokio::task::spawn_blocking(move || moments.wait_held("daemon-stop-on-its-way", 1));
    let asks = NatsAsks::new(world.nats().client().await, &planner);
    let closing = tokio::spawn({
        let worker = child.clone();
        async move {
            asks.close_child(
                "close".to_owned(),
                CloseChild {
                    worker,
                    with_children: false,
                },
            )
            .await
        }
    });
    // The stop is on its way to the run and is held there: the run lives, and the close has not been answered as final.
    on_its_way.await.expect("a task").expect("reached");
    assert!(
        !closing.is_finished(),
        "answered while the agent still works"
    );
    world
        .moments
        .release("daemon-stop-on-its-way")
        .expect("let go");
    runner.until_event(&run, "StopAsked").await;
    runner
        .ends(&child, &run, words::domain::Ending::Stopped, 1_000_000)
        .await;
    let closed = closing.await.expect("a task").expect("closed");
    assert_eq!(
        closed.kept.len(),
        1,
        "the folder that is kept is told, as the run was over when it was judged: {closed:?}"
    );
    runner.shutdown().await;
    node.shutdown().await;
}

/// The same for a close of a worker whose run lives: the close asks the run to stop, and nothing that happens after the answer of that
/// (a turn that ends, a message that waits) can overtake the stop.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_ends_after_the_close_was_answered_hands_nothing_to_the_agent_that_is_stopping()
{
    let world = World::new("close-turn-ends");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let mut runner = Runner::start(&world, "runner.db").await;
    runner.listen(&run).await;
    let _lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    runner.begin(&child, &run).await;
    let root = root_of(&run);
    runner
        .run()
        .record_agent_started(root.clone())
        .conversation("conversation-1")
        .pid(pid())
        .process_started("t")
        .send(&fact_id("agent-started"), LIMIT)
        .await
        .expect("started");
    runner
        .run()
        .record_ready_for_hand_over(root.clone())
        .send(&fact_id("ready"), LIMIT)
        .await
        .expect("ready");
    runner
        .run()
        .record_turn_started(root.clone())
        .messages(Vec::new())
        .send(&fact_id("turn"), LIMIT)
        .await
        .expect("a turn");
    NatsAsks::new(world.nats().client().await, &planner)
        .send_message(
            "m1".to_owned(),
            SendMessage {
                to: child.clone(),
                text: "now the docs".to_owned(),
                way: 1,
            },
        )
        .await
        .expect("sent");
    quiet(&node).await;
    world.moments.hold("daemon-stop-on-its-way").expect("held");
    let moments = world.moments.clone();
    let on_its_way =
        tokio::task::spawn_blocking(move || moments.wait_held("daemon-stop-on-its-way", 1));
    let closing = tokio::spawn({
        let (keeper, worker) = (node.daemon().keeper(), child.clone());
        async move {
            keeper
                .close_worker(CallId::from("close"), worker.as_str().into())
                .await
        }
    });
    on_its_way.await.expect("a task").expect("reached");
    runner
        .run()
        .record_turn_ended(root)
        .messages(Vec::new())
        .how(words::domain::TurnEnd::Answered)
        .text("done")
        .goes_on(false)
        .send(&fact_id("turn-ended"), LIMIT)
        .await
        .expect("turn ended");
    world
        .moments
        .release("daemon-stop-on-its-way")
        .expect("let go");
    runner.until_event(&run, "StopAsked").await;
    let events = runner.run_events(&run).await;
    let ended = events
        .iter()
        .position(|e| e == "TurnEnded")
        .expect("the turn ended");
    assert!(
        !events[ended..].contains(&"MessageHandedOver".to_owned()),
        "a message went to the agent that was being stopped by the close: {events:?}"
    );
    runner
        .ends(&child, &run, words::domain::Ending::Stopped, 1_000_000)
        .await;
    closing.await.expect("a task").expect("closed");
    runner.shutdown().await;
    node.shutdown().await;
}
