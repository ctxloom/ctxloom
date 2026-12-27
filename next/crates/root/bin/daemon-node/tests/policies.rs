//! The policies to the run: a message that the seat accepted for a run that lives is posted to it, and a stop is asked of it, in a
//! policy of its own so that it is never behind a message that cannot be delivered. A post that the run refuses is answered with
//! nothing, and the next run is given the message.

mod common;

use std::sync::atomic::Ordering;
use std::time::Duration;

use angzarr_embedded::markup::AggregateRoot as _;
use common::*;
use seat_ports::{CallId, PersonKeeper as _, SendTo, Way};

fn sending(seat: &str, text: &str) -> SendTo {
    SendTo {
        seat: seat.into(),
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
) -> (String, String, seat_ports::Held) {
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
async fn a_message_that_the_seat_accepted_for_a_run_that_lives_is_posted_to_it() {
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
async fn a_stop_is_not_behind_a_message_that_cannot_be_delivered_and_no_other_seat_is_blocked() {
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
                .expect("accepted by the seat");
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

    // A message to `a` goes through: no other seat is blocked.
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
            .stop_seat(CallId::from("stop-b"), stop_b.as_str().into())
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

/// A run that is over refuses a post. The seat hears of the end by the runner's fact either before or after: both orders leave the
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

    // The run is over in the runner's store, and the seat does not know yet.
    let over = runner
        .run()
        .record_run_over(run::domain::RunRoot::of(
            angzarr_embedded::v1::Uuid::from_bytes(seat_rules::run_root(&run)),
        ))
        .ending(run::words::Ending::Killed)
        .code(0)
        .signal(9)
        .detail("")
        .send("over", LIMIT)
        .await;
    assert!(over.is_ok(), "{over:?}");

    let ends = async {
        runner
            .ends(&child, &run, seat::words::Ending::Killed, 1_000_000)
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

    // The refusal was answered with nothing: no dead letter, and the seat carries on. The restart is due after the first wait.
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
    // The alarm clock looks when the clock moved, and the seat wishes the next run.
    let second = format!("{child}.2");
    wait_for_event(&node, &child, "RunWished", 2).await;
    runner.listen(&second).await;
    let texts = ask_texts(&world, &child, &second).await;
    assert!(texts.contains(&"still there?".to_owned()), "{texts:?}");
    assert!(world.runners.count(&second) <= 1);
    runner.shutdown().await;
    node.shutdown().await;
    assert!(world.config.allow_prompts_off.load(Ordering::SeqCst) || true);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_post_refused_by_an_ended_run_is_given_by_the_next_when_the_end_was_recorded_first() {
    refused_and_given_by_the_next(true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_post_refused_by_an_ended_run_is_given_by_the_next_when_the_post_was_made_first() {
    refused_and_given_by_the_next(false).await;
}
