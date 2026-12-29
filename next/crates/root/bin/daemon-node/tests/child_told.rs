//! A child is told at its launch that it is one: who it is, who its orchestrator is, how it reports and where it works, in the
//! guidance of every run of it. An orchestrator that a person started is told nothing new, and a plain answer at the end of a turn
//! reaches nobody by itself, which is why the child is told so.

mod common;

use common::*;
use runner_wire::wire::WhatToStart;
use runner_wire::{RunnerAsks as _, ToStart};
use runner_wire_nats::NatsAsks;
use worker_ports::{CallId, OpenWorker, PersonKeeper as _};

async fn guidance_of(world: &World, worker: &str, run: &str) -> String {
    let asks = NatsAsks::new(world.nats().client().await, worker);
    let ToStart::Order(order) = asks
        .what_to_start(WhatToStart {
            run: run.to_owned(),
        })
        .await
        .expect("an order")
    else {
        panic!("nothing to start")
    };
    order.loadout.expect("a loadout").guidance
}

#[tokio::test(flavor = "multi_thread")]
async fn a_child_is_told_that_it_is_one_and_the_person_s_worker_is_told_nothing_new() {
    let world = World::new("child-told");
    let node = world.start().await;
    let keeper = node.daemon().keeper();
    let started = node
        .on(async move {
            keeper
                .open_worker(
                    CallId::from("own"),
                    OpenWorker {
                        role: "planner".to_owned(),
                        title: None,
                        directory: "/work/project".into(),
                        one_off: None,
                        degraded: false,
                    },
                )
                .await
        })
        .await
        .expect("opened");
    let boss = started.worker.to_string();
    assert_eq!(
        started.order.expect("a terminal order").guidance,
        "be the planner",
        "a worker that a person started is told nothing new"
    );
    let child = open_child(&world, &boss, "c1", "dev").await;
    let told = guidance_of(&world, &child, &format!("{child}.1")).await;
    assert!(
        told.ends_with("be the dev"),
        "the role's guidance stays: {told}"
    );
    for part in [child.as_str(), boss.as_str(), "message_send"] {
        assert!(told.contains(part), "{part} is missing: {told}");
    }
    assert!(told.contains("your own git worktree, on branch"), "{told}");
    // A child whose role says "same folder" is told so, and not that it has a tree of its own.
    let shared = open_child(&world, &boss, "c2", "shared").await;
    let told = guidance_of(&world, &shared, &format!("{shared}.1")).await;
    assert!(told.contains("which you share with"), "{told}");
    assert!(!told.contains("your own git worktree"), "{told}");
    node.shutdown().await;
}

/// A turn that a child ends with a plain answer records it in the child's own worker, and nothing goes to its orchestrator: it has to
/// report with the message tool.
#[tokio::test(flavor = "multi_thread")]
async fn a_childs_plain_answer_reaches_nobody_by_itself() {
    let world = World::new("answer-reaches-nobody");
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let child = open_child(&world, &boss, "c1", "dev").await;
    let run = format!("{child}.1");
    let runner = Runner::start(&world, "runner.db").await;
    let _lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    let task = daemon_app::core::agent_call(&boss, "c1");
    runner
        .worker()
        .record_handed_over(daemon_app::shop::root(&child))
        .run(&run)
        .message(task.as_str())
        .send("h", LIMIT)
        .await
        .expect("handed over");
    runner
        .worker()
        .record_turn_done(daemon_app::shop::root(&child))
        .run(&run)
        .messages(vec![task.clone()])
        .how(words::domain::TurnEnd::Answered)
        .text("all green, boss")
        .turn(1)
        .pieces(0)
        .send("t", LIMIT)
        .await
        .expect("turn done");
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
    let theirs = worker_events(&node, &boss).await;
    let heard = theirs.iter().any(|e| match e {
        worker::domain::WorkerEvent::MessageAccepted(m) => m.text.text.contains("all green"),
        _ => false,
    });
    assert!(!heard, "{:?}", names(&theirs));
    runner.shutdown().await;
    node.shutdown().await;
}
