//! Whether the person has agreed to the project is a fact of the start, decided by the daemon at every start of a worker's run: its
//! order says it, with the items as the library has them now, and a start whose role cannot be read is not trusted.

mod common;

use std::sync::atomic::Ordering;

use common::*;
use runner_wire::wire::WhatToStart;
use runner_wire::{RunnerAsks as _, ToStart};
use runner_wire_nats::NatsAsks;
use worker_ports::{CallId, OpenWorker, PersonKeeper as _};

async fn loadout_of(world: &World, worker: &str) -> words::wire::Loadout {
    let asks = NatsAsks::new(world.nats().client().await, worker);
    let ToStart::Order(order) = asks
        .what_to_start(WhatToStart {
            run: format!("{worker}.1"),
        })
        .await
        .expect("an order")
    else {
        panic!("nothing to start")
    };
    order.loadout.expect("a loadout")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_start_says_whether_the_project_is_trusted_as_the_daemon_decides_it_each_time() {
    let world = World::new("trust-fact");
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
    let worker = started.worker.to_string();
    let state = |l: &words::wire::Loadout| {
        l.items
            .iter()
            .filter(|i| i.kind == "server")
            .map(|i| (i.name.clone(), i.state.clone()))
            .collect::<Vec<_>>()
    };
    // Not agreed: the order says so, and its server is held back.
    let first = loadout_of(&world, &worker).await;
    assert!(!first.trusted);
    assert_eq!(
        state(&first),
        [("search".to_owned(), "held_back".to_owned())]
    );
    // She agrees: the next start, which is a resume's, a clear's or a crash's as much as a first one, is told.
    world.config.trusted.store(true, Ordering::SeqCst);
    let then = loadout_of(&world, &worker).await;
    assert!(then.trusted);
    assert_eq!(state(&then), [("search".to_owned(), "given".to_owned())]);
    // The project changed since: the agreement is gone, and so is what it let in.
    world.config.trusted.store(false, Ordering::SeqCst);
    assert!(!loadout_of(&world, &worker).await.trusted);
    node.shutdown().await;
}
