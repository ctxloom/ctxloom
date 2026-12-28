//! The policies to the run: a message that the worker accepted for a run that lives is posted to it, and a stop is asked of it, in a
//! policy of its own so that it is never behind a message that cannot be delivered. A post that the run refuses is answered with
//! nothing, and the next run is given the message.

mod common;

use std::time::Duration;

use angzarr_embedded::markup::AggregateRoot as _;
use common::*;
use daemon_app::work::Work;
use worker_ports::{CallId, PersonKeeper as _, SendTo, Way};

fn sending(worker: &str, text: &str) -> SendTo {
    SendTo {
        worker: worker.into(),
        way: Way::Wake,
        text: text.to_owned(),
    }
}

async fn quiet(node: &Node) {
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
}

/// A child of a planner, its runner connected and its run begun in a scripted runner that listens for this run alone.
async fn working_child(
    world: &World,
    node: &Node,
    runner: &mut Runner,
    call: &str,
) -> (String, String, worker_ports::Held) {
    let (orchestrator, _) = open_terminal(node, &format!("{call}-orchestrator"), "planner").await;
    let child = open_child(world, &orchestrator, call, "dev").await;
    let run = format!("{child}.1");
    runner.listen(&run).await;
    let lock = world.take(&child);
    runner.connected(&child, &run, pid()).await;
    runner.begin(&child, &run).await;
    quiet(node).await;
    (child, run, lock)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_the_worker_accepted_for_a_run_that_lives_is_posted_to_it() {
    let world = World::new("post-to-run");
    let node = world.start().await;
    let mut runner = Runner::start(&world, "runner.db").await;
    let (child, run, _lock) = working_child(&world, &node, &mut runner, "c1").await;

    let keeper = node.daemon().keeper();
    let sent = node
        .on(async move {
            keeper
                .send(CallId::from("m1"), sending(&child, "hello"))
                .await
        })
        .await
        .expect("sent");
    assert!(!sent.resumed);
    quiet(&node).await;

    let events = runner.run_events(&run).await;
    assert_eq!(
        events.iter().filter(|e| *e == "MessagePosted").count(),
        1,
        "{events:?}"
    );
    runner.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stop_is_not_behind_a_message_that_cannot_be_delivered_and_no_other_worker_is_blocked() {
    let world = World::new("stop-not-behind");
    let node = world.start().await;
    let mut runner = Runner::start(&world, "runner.db").await;
    // Two children of one planner: `a` has a runner that listens, `b` has none that does.
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let a = open_child(&world, &planner, "ca", "dev").await;
    let b = open_child(&world, &planner, "cb", "dev").await;
    let (run_a, run_b) = (format!("{a}.1"), format!("{b}.1"));
    runner.listen(&run_a).await;
    let _lock_a = world.take(&a);
    runner.connected(&a, &run_a, pid()).await;
    runner.begin(&a, &run_a).await;
    // `b`'s runner reported itself and then went silent: its process and its lock are there, nobody listens.
    let mut gone = Runner::start(&world, "gone.db").await;
    gone.listen(&run_b).await;
    let _lock_b = world.take(&b);
    gone.connected(&b, &run_b, pid()).await;
    gone.begin(&b, &run_b).await;
    quiet(&node).await;
    gone.shutdown().await;

    let keeper = node.daemon().keeper();
    let (to_b, stop_b, to_a) = (b.clone(), b.clone(), a.clone());
    node.on({
        let keeper = keeper.clone();
        async move {
            keeper
                .send(CallId::from("to-b"), sending(&to_b, "lost on the way"))
                .await
                .expect("accepted by the worker");
        }
    })
    .await;
    quiet(&node).await;
    // The message to `b` found nobody: set aside, and the stream of `b` is blocked for that policy.
    let dead = node
        .on({
            let app = std::sync::Arc::clone(&node.daemon().app);
            async move {
                app.dead_letters(&(), &Default::default())
                    .await
                    .map(|l| l.dead_letters.len())
                    .unwrap_or(0)
            }
        })
        .await;
    assert_eq!(dead, 1, "one message set aside");

    // A message to `a` goes through: no other worker is blocked.
    node.on({
        let keeper = keeper.clone();
        async move {
            keeper
                .send(CallId::from("to-a"), sending(&to_a, "hello"))
                .await
                .expect("sent");
        }
    })
    .await;
    quiet(&node).await;
    assert!(runner
        .run_events(&run_a)
        .await
        .contains(&"MessagePosted".to_owned()));

    // A stop of `b` is asked of its run at once, though the stream of its messages is blocked: a runner that listens again gets it.
    let mut back = Runner::start(&world, "back.db").await;
    back.listen(&run_b).await;
    node.on(async move {
        keeper
            .stop_worker(CallId::from("stop-b"), stop_b.as_str().into())
            .await
    })
    .await
    .expect("stopped");
    quiet(&node).await;
    let events = back.run_events(&run_b).await;
    assert!(events.contains(&"StopAsked".to_owned()), "{events:?}");
    back.shutdown().await;
    runner.shutdown().await;
    node.shutdown().await;
}

/// A run that is over refuses a post. The worker hears of the end by the runner's fact either before or after: both orders leave the
/// message waiting, and the next run is given it.
async fn refused_and_given_by_the_next(end_first: bool) {
    let world = World::new(if end_first {
        "refused-end-first"
    } else {
        "refused-post-first"
    });
    let node = world.start().await;
    let mut runner = Runner::start(&world, "runner.db").await;
    let (child, run, _lock) = working_child(&world, &node, &mut runner, "c1").await;
    let keeper = node.daemon().keeper();

    // The run is over in the runner's store, and the worker does not know yet.
    let over = runner
        .run()
        .record_run_over(run::domain::RunRoot::of(
            angzarr_embedded::v1::Uuid::from_bytes(worker_rules::run_root(&run)),
        ))
        .ending(words::domain::Ending::Killed)
        .code(0)
        .signal(9)
        .detail("")
        .send("over", LIMIT)
        .await;
    assert!(over.is_ok(), "{over:?}");

    let ends = async {
        runner
            .ends(&child, &run, words::domain::Ending::Killed, 1_000_000)
            .await;
    };
    let post = {
        let (child, keeper) = (child.clone(), keeper.clone());
        node.on(async move {
            keeper
                .send(CallId::from("late"), sending(&child, "still there?"))
                .await
        })
    };
    if end_first {
        ends.await;
        quiet(&node).await;
        post.await.expect("accepted");
    } else {
        post.await.expect("accepted");
        quiet(&node).await;
        ends.await;
    }
    quiet(&node).await;

    // The refusal was answered with nothing: no dead letter, and the worker carries on. The restart is due after the first wait.
    let letters = node
        .on({
            let app = std::sync::Arc::clone(&node.daemon().app);
            async move {
                app.dead_letters(&(), &Default::default())
                    .await
                    .map(|l| l.dead_letters.len())
                    .unwrap_or(99)
            }
        })
        .await;
    assert_eq!(letters, 0, "a refused post leaves nothing set aside");
    world.advance(FIRST_WAIT + Duration::from_secs(1));
    // The alarm clock looks when the clock moved, and the worker wishes the next run.
    let second = format!("{child}.2");
    wait_for_event(&node, &child, "RunWished", 2).await;
    runner.listen(&second).await;
    let texts = ask_texts(&world, &child, &second).await;
    assert!(texts.contains(&"still there?".to_owned()), "{texts:?}");
    assert!(world.runners.count(&second) <= 1);
    runner.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_post_refused_by_an_ended_run_is_given_by_the_next_when_the_end_was_recorded_first() {
    refused_and_given_by_the_next(true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_post_refused_by_an_ended_run_is_given_by_the_next_when_the_post_was_made_first() {
    refused_and_given_by_the_next(false).await;
}

/// Two messages to a run that nobody serves: the first is set aside, the second is recorded behind it and waits there. Neither is
/// handled again by itself; the stream stays quiet from here on.
async fn two_set_aside(world: &World, node: &Node) -> (String, String, worker_ports::Held) {
    let (planner, _) = open_terminal(node, "orchestrator", "planner").await;
    let child = open_child(world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let mut gone = Runner::start(world, "gone.db").await;
    gone.listen(&run).await;
    let lock = world.take(&child);
    gone.connected(&child, &run, pid()).await;
    gone.begin(&child, &run).await;
    quiet(node).await;
    gone.shutdown().await;
    let keeper = node.daemon().keeper();
    for (call, text) in [("m1", "first"), ("m2", "second")] {
        let (keeper, worker) = (keeper.clone(), child.clone());
        node.on(async move {
            keeper
                .send(CallId::from(call), sending(&worker, text))
                .await
                .expect("accepted by the worker")
        })
        .await;
        quiet(node).await;
    }
    (child, run, lock)
}

fn posted(events: &[String]) -> usize {
    events.iter().filter(|e| *e == "MessagePosted").count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_put_back_of_a_worker_leaves_no_message_waiting_behind_the_one_that_was_set_aside() {
    let world = World::new("put-back-behind");
    let node = world.start().await;
    let (child, run, _lock) = two_set_aside(&world, &node).await;
    let mut back = Runner::start(&world, "back.db").await;
    back.listen(&run).await;
    let work = Work::new(daemon_app::shop::Handle::default(), world.outside());
    work.handle.fill(std::sync::Arc::clone(&node.daemon().app));
    daemon_app::default_watch_runner::put_back_worker(&work, &child).await;
    // angzarr goes on with the stream by itself, as the bus's ordinary work and not part of the call: the App's quiet is its end.
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
    // No other event of the stream, and no catch-up of ours: both are posted, in order.
    let events = back.run_events(&run).await;
    assert_eq!(posted(&events), 2, "{events:?}");
    back.shutdown().await;
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_starts_with_two_messages_set_aside_leaves_none_waiting_once_the_runner_listens(
) {
    let world = World::new("start-behind");
    let node = world.start().await;
    let (_, run, _lock) = two_set_aside(&world, &node).await;
    node.kill();
    let mut back = Runner::start(&world, "back.db").await;
    back.listen(&run).await;
    let node = world.start().await;
    // The daemon's own put-back at its start runs on tasks: their end is the call's.
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
    node.daemon().put_back_done().await;
    let events = back.run_events(&run).await;
    assert_eq!(posted(&events), 2, "{events:?}");
    back.shutdown().await;
    node.shutdown().await;
}
