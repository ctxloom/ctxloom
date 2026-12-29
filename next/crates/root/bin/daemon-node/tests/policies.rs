//! The policies to the run: a message that the worker accepted for a run that lives is posted to it, and a stop is asked of it, in a
//! policy of its own so that it is never behind a message that cannot be delivered. A post that the run refuses is answered with
//! nothing, and the next run is given the message.

mod common;

use std::time::Duration;

use angzarr_embedded::markup::AggregateRoot as _;
use common::*;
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
    let before = world.holds();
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
    // The message to `b` found nobody: it WAITS, and is sent again with growing pauses (angzarr d6363c09); no dead letter is made.
    world.held(before).await;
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
    assert_eq!(dead, 0, "the message waits; nothing is set aside");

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
    // Not `quiet`: the stream of `b` waits, and nothing is quiet while it does.
    runner.until_event(&run_a, "MessagePosted").await;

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
    back.until_event(&run_b, "StopAsked").await;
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

/// Two messages to a run that nobody serves: the first WAITS, held and sent again with growing pauses (angzarr d6363c09; no dead
/// letter is made), the second is recorded behind it and waits there. Nothing is "quiet" from here on, until a runner listens.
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
        let before = world.holds();
        node.on(async move {
            keeper
                .send(CallId::from(call), sending(&worker, text))
                .await
                .expect("accepted by the worker")
        })
        .await;
        // The first is held with its alert; the second is behind it in the same stream and is not tried.
        if call == "m1" {
            world.held(before).await;
        }
    }
    (child, run, lock)
}

fn posted(events: &[String]) -> usize {
    events.iter().filter(|e| *e == "MessagePosted").count()
}

#[tokio::test(flavor = "multi_thread")]
async fn both_waiting_messages_are_posted_in_order_once_the_runner_listens() {
    let world = World::new("waiting-behind");
    let node = world.start().await;
    let (_, run, _lock) = two_set_aside(&world, &node).await;
    let mut back = Runner::start(&world, "back.db").await;
    back.listen(&run).await;
    // What the stream holds is sent again by angzarr itself, with no call of ours.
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
async fn a_daemon_that_starts_with_two_messages_waiting_leaves_none_waiting_once_the_runner_listens(
) {
    let world = World::new("start-behind");
    let node = world.start().await;
    let (_, run, _lock) = two_set_aside(&world, &node).await;
    node.kill();
    let mut back = Runner::start(&world, "back.db").await;
    back.listen(&run).await;
    let node = world.start().await;
    // What the start finds waiting is given with no call of ours.
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
    let events = back.run_events(&run).await;
    assert_eq!(posted(&events), 2, "{events:?}");
    back.shutdown().await;
    node.shutdown().await;
}

/// The daemon's log hears angzarr's alert: a message to a run that nobody serves is held, and when its few quick tries are spent the
/// log has one line that names the handler, the stream and the code, and nothing of the message, and no dead letter is made.
#[tokio::test(flavor = "multi_thread")]
async fn an_event_held_for_a_run_that_is_away_is_a_line_of_the_log_that_holds_no_word_of_the_message(
) {
    let world = World::new("alert-line");
    let node = world.start().await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let mut gone = Runner::start(&world, "gone.db").await;
    gone.listen(&run).await;
    let _lock = world.take(&child);
    gone.connected(&child, &run, pid()).await;
    gone.begin(&child, &run).await;
    quiet(&node).await;
    gone.shutdown().await;
    let keeper = node.daemon().keeper();
    let worker = child.clone();
    let before = world.holds();
    node.on(async move {
        keeper
            .send(
                CallId::from("m1"),
                sending(&worker, "test-secret-prompt-text"),
            )
            .await
            .expect("accepted by the worker")
    })
    .await;
    world.held(before).await;
    let lines: Vec<String> = world
        .log
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    let held: Vec<&String> = lines.iter().filter(|l| l.contains(HOLDS)).collect();
    assert!(!held.is_empty(), "{lines:?}");
    assert!(
        held[0].contains("reactor-post-to-run")
            && held[0].contains("worker/")
            && held[0].contains("ANGZARR_REASON_HANDLER_UNAVAILABLE"),
        "{}",
        held[0]
    );
    assert!(
        lines.iter().all(|l| !l.contains("test-")),
        "nothing of the message is in the log: {lines:?}"
    );
    node.shutdown().await;
}

/// The invariant of the settings' pauses (`Settings::held_retry`): a runner that is back is sent what was held for it within the
/// largest of them, however long it was away. Here the largest is 0.2 s and the window 1 s, so that angzarr's own curve (1 s, each
/// 1.6 times the one before, up to 120 s), which is what a daemon gets without `retry_on`, is too slow. The pauses are timed on the real clock, which a test cannot move.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_held_for_a_runner_that_is_away_is_sent_within_the_largest_pause_of_the_settings_once_it_listens(
) {
    use angzarr_embedded::angzarr_bus::Backoff;
    use angzarr_embedded::SignedDuration;
    let world = World::new("held-largest-pause");
    let node = world
        .start_held(Backoff {
            initial: SignedDuration::from_millis(50),
            multiplier: 1.6,
            max: SignedDuration::from_millis(200),
            jitter: 0.0,
        })
        .await;
    let (planner, _) = open_terminal(&node, "orchestrator", "planner").await;
    let child = open_child(&world, &planner, "c1", "dev").await;
    let run = format!("{child}.1");
    let keeper = node.daemon().keeper();
    let worker = child.clone();
    let before = world.holds();
    node.on(async move {
        keeper
            .send(CallId::from("m1"), sending(&worker, "hello"))
            .await
            .expect("accepted by the worker")
    })
    .await;
    // Held, its few quick tries spent. The runner stays away for 3 s: by the settings its pauses are at their largest by then, by
    // angzarr's own curve (tries 1, 2.6 and 5.2 s after the alert) the next try is more than 1 s after this moment.
    world.held(before).await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let mut back = Runner::start(&world, "back.db").await;
    back.listen(&run).await;
    let _lock = world.take(&child);
    let posted = tokio::time::timeout(
        Duration::from_secs(1),
        back.until_event(&run, "MessagePosted"),
    )
    .await;
    assert!(
        posted.is_ok(),
        "the message waited for more than the largest pause"
    );
    back.shutdown().await;
    node.shutdown().await;
}
