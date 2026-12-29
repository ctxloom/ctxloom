//! What crosses the bus is limited, and whoever sends what cannot arrive is told at once, before anything is recorded; what was
//! accepted arrives, and no text that is too large blocks another. The limits are `runner_wire::limits`.

mod common;

use common::*;
use runner_wire::limits::{TEXT_LIMIT, WAITING_LIMIT};
use runner_wire::wire::{OpenChild, SendMessage, WhatToStart};
use runner_wire::{AskError, Refusal, RunnerAsks as _, ToStart};
use runner_wire_nats::NatsAsks;
use worker_ports::{
    CallId, OpenWorker, PersonFailure, PersonKeeper as _, Refusal as Said, SendTo, Way,
};

fn sending(worker: &str, text: String) -> SendTo {
    SendTo {
        worker: worker.into(),
        way: Way::Wake,
        text,
    }
}

async fn quiet(node: &Node) {
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
}

async fn send(node: &Node, call: &str, to: &str, text: String) -> Result<(), PersonFailure> {
    let keeper = node.daemon().keeper();
    let (call, to) = (CallId::from(call), to.to_owned());
    node.on(async move { keeper.send(call, sending(&to, text)).await.map(drop) })
        .await
}

fn too_large(failure: Result<(), PersonFailure>) -> (String, u64, u64) {
    match failure {
        Err(PersonFailure::Refused(Said::TooLarge { what, size, limit })) => (what, size, limit),
        other => panic!("not refused as too large: {other:?}"),
    }
}

/// A message of the limit reaches the run that lives; one byte more is refused with its size and the limit, nothing of it is
/// recorded, and the message after it arrives: a text that cannot arrive blocks none.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_of_the_limit_arrives_and_one_byte_more_is_refused_before_it_is_recorded() {
    let world = World::new("size-message");
    let node = world.start().await;
    let mut runner = Runner::start(&world, "runner.db").await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let child = open_child(&world, &boss, "c1", "dev").await;
    let run = format!("{child}.1");
    runner.listen(&run).await;
    let _lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    runner.begin(&child, &run).await;
    quiet(&node).await;

    send(&node, "m-limit", &child, "x".repeat(TEXT_LIMIT))
        .await
        .expect("a text of the limit is accepted");
    let refused = send(&node, "m-over", &child, "x".repeat(TEXT_LIMIT + 1)).await;
    assert_eq!(
        too_large(refused),
        (
            "message".to_owned(),
            TEXT_LIMIT as u64 + 1,
            TEXT_LIMIT as u64
        )
    );
    send(&node, "m-after", &child, "after".to_owned())
        .await
        .expect("the next message is not blocked");
    quiet(&node).await;

    let posted = runner
        .run_events(&run)
        .await
        .iter()
        .filter(|e| *e == "MessagePosted")
        .count();
    assert_eq!(posted, 2, "the one of the limit and the one after it");
    let recorded = worker_events(&node, &child).await;
    assert!(
        !recorded.iter().any(|e| matches!(e,
            worker::domain::WorkerEvent::MessageAccepted(m) if m.text.id == "m-over")),
        "{:?}",
        names(&recorded)
    );
    runner.shutdown().await;
    node.shutdown().await;
}

/// What an agent sends over the bus is told in the same words, at the asker and without a round trip, also above the bus's own
/// limit; a task is a text too and is refused before a worktree is made.
#[tokio::test(flavor = "multi_thread")]
async fn an_agents_message_and_task_over_the_limit_are_refused_and_no_worktree_is_made() {
    let world = World::new("size-agent");
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let child = open_child(&world, &boss, "c1", "dev").await;
    let asks = NatsAsks::new(world.nats().client().await, &boss);
    for size in [TEXT_LIMIT + 1, 3 * 1024 * 1024] {
        let refused = asks
            .send_message(
                format!("big-{size}"),
                SendMessage {
                    to: child.clone(),
                    text: "x".repeat(size),
                    way: 0,
                },
            )
            .await;
        assert!(
            matches!(&refused, Err(AskError::Refused(Refusal::TooLarge { what, size: s, .. }))
                if what == "message" && *s == size as u64),
            "{refused:?}"
        );
    }
    let made = world.trees.made().len();
    let refused = asks
        .open_child(
            "big-task".to_owned(),
            OpenChild {
                role: "dev".to_owned(),
                task: "x".repeat(TEXT_LIMIT + 1),
                directory: String::new(),
            },
        )
        .await;
    assert!(
        matches!(&refused, Err(AskError::Refused(Refusal::TooLarge { what, .. })) if what == "task"),
        "{refused:?}"
    );
    assert_eq!(
        world.trees.made().len(),
        made,
        "no tree for a task that cannot arrive"
    );
    // A task of the limit opens a child and arrives whole in the order.
    let second = asks
        .open_child(
            "fit-task".to_owned(),
            OpenChild {
                role: "dev".to_owned(),
                task: "t".repeat(TEXT_LIMIT),
                directory: String::new(),
            },
        )
        .await
        .expect("a task of the limit opens a child")
        .worker;
    let theirs = NatsAsks::new(world.nats().client().await, &second);
    let ToStart::Order(order) = theirs
        .what_to_start(WhatToStart {
            run: format!("{second}.1"),
        })
        .await
        .expect("an order")
    else {
        panic!("nothing to start")
    };
    assert_eq!(order.texts[0].text.len(), TEXT_LIMIT);
    node.shutdown().await;
}

/// A role whose guidance cannot arrive is refused when a worker of it is opened.
#[tokio::test(flavor = "multi_thread")]
async fn a_role_whose_guidance_is_over_the_limit_opens_no_worker() {
    let world = World::new("size-guidance");
    let node = world.start().await;
    let keeper = node.daemon().keeper();
    let refused = node
        .on(async move {
            keeper
                .open_worker(
                    CallId::from("g1"),
                    OpenWorker {
                        role: "windy".to_owned(),
                        title: None,
                        directory: "/work/project".into(),
                        one_off: None,
                        degraded: false,
                    },
                )
                .await
                .map(drop)
        })
        .await;
    let (what, size, limit) = too_large(refused);
    assert_eq!(
        (what.as_str(), size, limit),
        ("guidance", TEXT_LIMIT as u64 + 1, TEXT_LIMIT as u64)
    );
    node.shutdown().await;
}

/// Messages that are each allowed and together too many: the one that would pass the limit of what waits is refused, a small one
/// after it is not, and what waits arrives whole in the one order.
#[tokio::test(flavor = "multi_thread")]
async fn waiting_messages_that_are_each_allowed_are_refused_at_their_limit_together_and_arrive_whole(
) {
    let world = World::new("size-waiting");
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let child = open_child(&world, &boss, "c1", "dev").await;
    let fits = WAITING_LIMIT / TEXT_LIMIT - 1;
    for n in 0..fits {
        send(&node, &format!("w{n}"), &child, "w".repeat(TEXT_LIMIT))
            .await
            .unwrap_or_else(|e| panic!("message {n} is allowed: {e:?}"));
    }
    let refused = send(&node, "w-over", &child, "w".repeat(TEXT_LIMIT)).await;
    let (what, _, limit) = too_large(refused);
    assert_eq!(
        (what.as_str(), limit),
        ("waiting messages", WAITING_LIMIT as u64)
    );
    send(&node, "w-small", &child, "small".to_owned())
        .await
        .expect("a small one still fits");
    // A repeat of a message that was accepted is not counted twice.
    send(&node, "w0", &child, "w".repeat(TEXT_LIMIT))
        .await
        .expect("a repeat is the same message");

    let asks = NatsAsks::new(world.nats().client().await, &child);
    let ToStart::Order(order) = asks
        .what_to_start(WhatToStart {
            run: format!("{child}.1"),
        })
        .await
        .expect("an order")
    else {
        panic!("nothing to start")
    };
    let bytes: usize = order.texts.iter().map(|t| t.text.len()).sum();
    assert_eq!(
        order.texts.len(),
        1 + fits + 1,
        "the task, what fits, the small one"
    );
    assert!(bytes > WAITING_LIMIT - TEXT_LIMIT, "{bytes}");
    node.shutdown().await;
}
