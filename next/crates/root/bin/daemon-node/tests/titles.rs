//! A title: the model is asked once for each try, recorded before it is asked; a daemon that dies in between asks no more; a limit's
//! retry comes when the limit has lifted.

mod common;

use std::time::Duration;

use common::*;
use worker_ports::ModelFailure;

fn titled(events: &[worker::domain::WorkerEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            worker::domain::WorkerEvent::TitleSet(set) => Some(set.title.clone()),
            _ => None,
        })
        .collect()
}

fn world(name: &str) -> World {
    let world = World::new(name);
    *world.config.title_model.lock().unwrap() = "haiku".to_owned();
    world
}

async fn child(world: &World, node: &Node) -> String {
    let (planner, _) = open_terminal(node, "orchestrator", "planner").await;
    open_child(world, &planner, "c1", "dev").await
}

#[tokio::test(flavor = "multi_thread")]
async fn the_model_is_asked_once_for_the_first_message_of_a_conversation_and_its_answer_is_the_title(
) {
    let world = world("title-made");
    world.model.answers(Ok("Checking the tests".to_owned()));
    let node = world.start().await;
    let worker = child(&world, &node).await;
    wait_for_event(&node, &worker, "TitleSet", 1).await;
    let events = worker_events(&node, &worker).await;
    assert_eq!(titled(&events), ["Checking the tests"]);
    let asked = world.model.asked();
    assert_eq!(asked.len(), 1, "one question: {asked:?}");
    assert_eq!(asked[0].0, "haiku");
    assert!(asked[0].1.contains("check the tests"), "{}", asked[0].1);
    let called = names(&events)
        .iter()
        .position(|n| n == "TitleCalled")
        .expect("the call was recorded");
    let set = names(&events)
        .iter()
        .position(|n| n == "TitleSet")
        .expect("the title");
    assert!(called < set, "the call is recorded before its answer");
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_model_named_means_no_question_and_no_title() {
    let world = World::new("title-none");
    let node = world.start().await;
    let worker = child(&world, &node).await;
    wait_for_event(&node, &worker, "TitleWanted", 1).await;
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
    assert!(world.model.asked().is_empty());
    assert!(!names(&worker_events(&node, &worker).await).contains(&"TitleCalled".to_owned()));
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_dies_between_the_record_and_the_answer_asks_no_more_and_the_worker_has_no_title(
) {
    let world = world("title-killed");
    world.model.hold(true);
    let node = world.start().await;
    let worker = child(&world, &node).await;
    wait_for_event(&node, &worker, "TitleCalled", 1).await;
    // The question is on its way and is held; the daemon is killed.
    node.kill();
    world.model.hold(false);
    let node = world.start().await;
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
    let events = worker_events(&node, &worker).await;
    assert_eq!(
        world.model.asked().len(),
        1,
        "the restart asked nothing: {:?}",
        world.model.asked()
    );
    assert_eq!(
        names(&events)
            .iter()
            .filter(|n| *n == "TitleCalled")
            .count(),
        1
    );
    assert!(titled(&events).is_empty(), "no title for that conversation");
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_usage_limit_is_waited_out_and_the_title_is_asked_again_once_when_it_has_lifted() {
    let world = world("title-limit");
    // The limit lifts 10 minutes after the clock's present moment (1_000_000).
    world.model.answers(Err(ModelFailure::UsageLimit {
        lifts_at: Some(worker_ports::At::from_unix(Duration::from_secs(1_000_600))),
    }));
    world.model.answers(Ok("Checking the tests".to_owned()));
    let node = world.start().await;
    let worker = child(&world, &node).await;
    wait_for_event(&node, &worker, "TitleFailed", 1).await;
    let events = worker_events(&node, &worker).await;
    assert!(titled(&events).is_empty(), "no title yet");
    assert!(names(&events).contains(&"TitleRetryDue".to_owned()));
    assert_eq!(world.model.asked().len(), 1);
    world.advance(Duration::from_secs(601));
    wait_for_event(&node, &worker, "TitleSet", 1).await;
    let events = worker_events(&node, &worker).await;
    assert_eq!(titled(&events), ["Checking the tests"]);
    assert_eq!(world.model.asked().len(), 2, "one try more, and no more");
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_title_set_by_hand_stays_and_a_retitle_without_a_text_asks_the_model_under_a_new_try() {
    use worker_ports::{CallId, PersonKeeper as _};
    let world = world("title-retitle");
    world.model.answers(Ok("Checking the tests".to_owned()));
    world.model.answers(Ok("Testing again".to_owned()));
    let node = world.start().await;
    let worker = child(&world, &node).await;
    wait_for_event(&node, &worker, "TitleSet", 1).await;
    let keeper = node.daemon().keeper();
    let by_hand = {
        let (keeper, worker) = (keeper.clone(), worker.clone());
        node.on(async move {
            keeper
                .retitle_worker(
                    CallId::from("r1"),
                    worker.as_str().into(),
                    "Night work".into(),
                )
                .await
        })
        .await
        .expect("set")
    };
    assert_eq!((by_hand.set, by_hand.asked), (true, false));
    let anew = {
        let worker = worker.clone();
        node.on(async move {
            keeper
                .retitle_worker(CallId::from("r2"), worker.as_str().into(), String::new())
                .await
        })
        .await
        .expect("asked")
    };
    assert_eq!((anew.set, anew.asked), (false, true));
    wait_for_event(&node, &worker, "TitleSet", 3).await;
    let events = worker_events(&node, &worker).await;
    assert_eq!(
        titled(&events),
        ["Checking the tests", "Night work", "Testing again"]
    );
    assert_eq!(
        world.model.asked().len(),
        2,
        "a try of its own, called once"
    );
    node.shutdown().await;
}

/// Review of 28 December, finding 7. With no title model named, a retitle without a text asks nobody: it is refused and the setting is
/// named, not answered as "a new title is asked of the model". A title set by hand needs no model.
#[tokio::test(flavor = "multi_thread")]
async fn a_retitle_without_a_text_is_refused_when_no_model_is_named_and_names_the_setting() {
    use worker_ports::{CallId, PersonFailure, PersonKeeper as _};
    let world = World::new("title-retitle-none");
    let node = world.start().await;
    let worker = child(&world, &node).await;
    let keeper = node.daemon().keeper();
    let refused = {
        let (keeper, worker) = (keeper.clone(), worker.clone());
        node.on(async move {
            keeper
                .retitle_worker(CallId::from("r1"), worker.as_str().into(), String::new())
                .await
        })
        .await
        .expect_err("refused")
    };
    match refused {
        PersonFailure::NotBuilt(why) => assert!(why.to_string().contains("title.model"), "{why}"),
        other => panic!("{other:?}"),
    }
    let by_hand = node
        .on(async move {
            keeper
                .retitle_worker(
                    CallId::from("r2"),
                    worker.as_str().into(),
                    "Night work".into(),
                )
                .await
        })
        .await
        .expect("set");
    assert_eq!((by_hand.set, by_hand.asked), (true, false));
    node.shutdown().await;
}
