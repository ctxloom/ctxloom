//! What the person's inbox is told of a start: a worker that goes on without what it was opened with, and one that does not go on because
//! a hook that can forbid something cannot be carried by its program. Each is one entry of its own, made once, and a start that loses
//! nothing makes none.

mod common;

use std::sync::atomic::Ordering;

use common::*;
use runner_wire::wire::WhatToStart;
use runner_wire::{RunnerAsks as _, ToStart};
use runner_wire_nats::NatsAsks;
use worker_ports::{CallId, OpenWorker, PersonKeeper as _};

async fn what_to_start(world: &World, worker: &str) -> ToStart {
    NatsAsks::new(world.nats().client().await, worker)
        .what_to_start(WhatToStart {
            run: format!("{worker}.1"),
        })
        .await
        .expect("an answer")
}

async fn opened(world: &World, node: &Node) -> String {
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
    let _ = world;
    started.worker.to_string()
}

async fn inbox(node: &Node) -> Vec<worker_ports::Entry> {
    // The projections have what was recorded when the application is quiet.
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
    let keeper = node.daemon().keeper();
    node.on(async move { keeper.list_inbox(false).await.expect("the inbox") })
        .await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_that_goes_on_without_what_it_was_opened_with_says_so_in_the_inbox_once() {
    let world = World::new("start-noted");
    let node = world.start().await;
    let worker = opened(&world, &node).await;
    // Nothing is lost: it goes on, and nothing is said.
    assert!(matches!(
        what_to_start(&world, &worker).await,
        ToStart::Order(_)
    ));
    assert!(inbox(&node).await.is_empty());
    // The fragment `testing` is gone from the library since.
    world.config.testing_gone.store(true, Ordering::SeqCst);
    assert!(matches!(
        what_to_start(&world, &worker).await,
        ToStart::Order(_)
    ));
    let entries = inbox(&node).await;
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert!(
        entries[0].what.contains("goes on without") && entries[0].what.contains("fragment testing"),
        "{:?}",
        entries[0]
    );
    assert_eq!(entries[0].from.as_str(), worker);
    // Asked again by the same run, it is the same entry.
    let _ = what_to_start(&world, &worker).await;
    assert_eq!(inbox(&node).await.len(), 1);
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_worker_whose_guard_cannot_be_carried_does_not_go_on_and_the_inbox_says_why() {
    let world = World::new("guard-lost");
    let node = world.start().await;
    let worker = opened(&world, &node).await;
    world.config.guard_lost.store(true, Ordering::SeqCst);
    let ToStart::Nothing(nothing) = what_to_start(&world, &worker).await else {
        panic!("it was given an order");
    };
    assert!(nothing.why.contains("guard"), "{}", nothing.why);
    let entries = inbox(&node).await;
    assert_eq!(entries.len(), 1, "{entries:?}");
    let said = &entries[0].what;
    assert!(
        said.contains("did not go on")
            && said.contains("no-push")
            && said.contains("guards.allow-lost-for"),
        "{said}"
    );
    node.shutdown().await;
}
