//! A clear that the command or the orchestrator's tool answers has been taken by the run: nothing that happens after the answer (a turn
//! that ends, a message that waits) can overtake it. Rule: RUN-FEED-009 (the next conversation has the waiting messages).

mod common;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use common::*;
use run::domain::RunRoot;
use runner_wire::wire::SendMessage;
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

/// The clear is held on its way from the worker's record to the run (the reactor that asks it): nothing is answered, for the run has not
/// told that it took the clear. When it has, the command answers, and then the turn ends: the message that waits must not be handed to
/// the conversation that is being cleared.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_ends_after_the_clear_was_answered_hands_nothing_to_the_old_conversation() {
    let world = World::new("clear-first");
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
    world.moments.hold("daemon-clear-on-its-way").expect("held");
    let keeper = node.daemon().keeper();
    let moments = world.moments.clone();
    let on_its_way =
        tokio::task::spawn_blocking(move || moments.wait_held("daemon-clear-on-its-way", 1));
    let asking = tokio::spawn({
        let (keeper, worker) = (keeper.clone(), child.clone());
        async move {
            keeper
                .clear_worker(CallId::from("clear"), worker.as_str().into())
                .await
        }
    });
    // The clear is held on its way, and the run has not taken it: nothing is answered.
    on_its_way.await.expect("a task").expect("reached");
    assert!(
        !asking.is_finished(),
        "answered while the clear was still on its way to the run"
    );
    world
        .moments
        .release("daemon-clear-on-its-way")
        .expect("let go");
    let cleared = asking.await.expect("a task").expect("answered");
    assert!(!cleared.waits, "the clear was taken: {cleared:?}");
    // The answer is made: the run holds the clear. The agent lets go of its turn now.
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
    quiet(&node).await;
    let events = runner.run_events(&run).await;
    let ended = events
        .iter()
        .position(|e| e == "TurnEnded")
        .expect("the turn ended");
    assert!(
        !events[ended..].contains(&"MessageHandedOver".to_owned()),
        "a message went to the conversation that was being cleared: {events:?}"
    );
    runner.shutdown().await;
    node.shutdown().await;
}

/// A run whose runner is not there cannot take the clear: when the wait of ctxloom's clock is over the answer says that it is recorded and
/// not yet confirmed, and the clear is not lost (the worker holds it).
#[tokio::test(flavor = "multi_thread")]
async fn a_clear_that_the_run_cannot_take_says_that_it_is_recorded_and_not_confirmed() {
    let world = World::new("clear-unconfirmed");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let keeper = node.daemon().keeper();
    let before = world.holds();
    let asking = tokio::spawn({
        let (keeper, worker) = (keeper.clone(), child.clone());
        async move {
            keeper
                .clear_worker(CallId::from("clear"), worker.as_str().into())
                .await
        }
    });
    wait_for_event(&node, &child, "ClearWished", 1).await;
    // The clear cannot be passed to a run that nobody serves: it WAITS, held with its alert (angzarr d6363c09).
    world.held(before).await;
    // Nobody tells that the clear was taken: the answer is made when the wait of ctxloom's clock is over.
    world.pass(daemon_app::core::CLEAR_WAIT).await;
    let cleared = asking.await.expect("a task").expect("answered");
    assert!(cleared.had_run && cleared.waits, "{cleared:?}");
    node.shutdown().await;
}
