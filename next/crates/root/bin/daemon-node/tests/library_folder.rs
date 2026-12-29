//! A worker's opening records the folder whose library its role was read from: where the person's command ran; for a child that of
//! its orchestrator (a grandchild's too), and not that of its own worktree; sent to another project, that project's.

mod common;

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
async fn a_child_and_a_grandchild_read_the_library_of_the_folder_where_the_orchestrator_was_started(
) {
    let world = World::new("library-folder");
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
    // Where the home layer was read from is recorded on every opening, for the runner to read the same place.
    assert_eq!(
        loadout_of(&world, &boss).await.library_home,
        "/the/daemons/home/.ctxloom"
    );
    assert_eq!(
        loadout_of(&world, &boss).await.library_folder,
        "/work/project"
    );
    let child = open_child(&world, &boss, "c1", "dev").await;
    let in_child = loadout_of(&world, &child).await;
    // The daemon, when it answers the runner of the child, looks for the role in that library too, and not in the child's tree.
    assert_eq!(
        world.config.asked_in.lock().unwrap().last().unwrap(),
        std::path::Path::new("/work/project")
    );
    assert_eq!(in_child.library_folder, "/work/project");
    assert_eq!(in_child.library_home, "/the/daemons/home/.ctxloom");
    assert_ne!(
        in_child.folder, "/work/project",
        "the child works in a tree of its own"
    );
    let grandchild = open_child(&world, &child, "g1", "dev").await;
    assert_eq!(
        loadout_of(&world, &grandchild).await.library_folder,
        "/work/project"
    );
    node.shutdown().await;
}
