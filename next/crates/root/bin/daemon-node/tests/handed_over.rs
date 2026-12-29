//! A message that the agent took while its runner was killed before it told the daemon: the runner's own record holds it, and the
//! daemon learns of it when the runner is found gone, so that the one who sent it is told that it may have been lost.

mod common;

use common::*;
use run::domain::{MessageHandedOver, TurnEnded, TurnStarted};
use runner_wire::wire::SendMessage;
use runner_wire::RunnerAsks as _;
use runner_wire_nats::NatsAsks;

async fn quiet(node: &Node) {
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_that_only_the_runners_record_says_was_taken_is_told_as_maybe_lost_to_its_sender()
{
    // The record ends after the hand-over, or after the turn that it began: the runner was killed at either moment.
    for began_the_turn in [false, true] {
        told_of_loss(began_the_turn).await;
    }
}

/// Review of 28 December (second round), finding 5: the record holds the hand-over and the finished turn, and neither was reported
/// before the runner was killed: the message was answered, and nobody is told that it may have been lost.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_whose_turn_the_runners_record_holds_as_finished_is_not_told_as_maybe_lost() {
    let world = World::new("handed-over-answered");
    let node = world.start().await;
    let (person, run) = open_terminal(&node, "own", "planner").await;
    let child = open_child(&world, &person, "c1", "dev").await;
    let mut runner = Runner::start(&world, "runner.db").await;
    // The runs that are written to are served: a message to a run that nobody serves WAITS (angzarr d6363c09), and nothing is quiet
    // while it does.
    runner.listen(&run).await;
    runner.listen(&format!("{child}.1")).await;
    let lock = world.take(&person);
    runner.connected(&person, &run, pid()).await;
    quiet(&node).await;
    let asks = NatsAsks::new(world.nats().client().await, &child);
    asks.send_message(
        "m1".to_owned(),
        SendMessage {
            to: person.clone(),
            text: "check the tests".to_owned(),
            way: 1,
        },
    )
    .await
    .expect("sent");
    quiet(&node).await;
    let id = daemon_app::core::agent_call(&child, "m1");
    world.records.hold(vec![
        MessageHandedOver {
            message: id.clone(),
            way: words::domain::Way::Wake,
            following: Vec::new(),
        }
        .into(),
        TurnStarted {
            messages: vec![id.clone()],
        }
        .into(),
        TurnEnded {
            messages: vec![id],
            how: words::domain::TurnEnd::Answered,
            text: "the tests pass".to_owned(),
            turn: 1,
            pieces: 0,
            goes_on: false,
        }
        .into(),
    ]);
    drop(lock);
    wait_for_event(&node, &person, "RunEnded", 1).await;
    quiet(&node).await;
    let events = worker_events(&node, &person).await;
    let lost: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            worker::domain::WorkerEvent::RunEnded(end) if !end.maybe_lost.is_empty() => {
                Some(end.maybe_lost.clone())
            }
            _ => None,
        })
        .collect();
    assert!(
        lost.is_empty(),
        "answered, and told as perhaps lost: {lost:?}"
    );
    let told = worker_events(&node, &child)
        .await
        .iter()
        .filter(|e| matches!(e, worker::domain::WorkerEvent::MessageAccepted(m) if m.text.from == "ctxloom"))
        .count();
    assert_eq!(told, 0, "the sender is told nothing of a loss");
    runner.shutdown().await;
    node.shutdown().await;
}

async fn told_of_loss(began_the_turn: bool) {
    let world = World::new(if began_the_turn {
        "handed-over-turn"
    } else {
        "handed-over-record"
    });
    let node = world.start().await;
    let (person, run) = open_terminal(&node, "own", "planner").await;
    let child = open_child(&world, &person, "c1", "dev").await;
    let mut runner = Runner::start(&world, "runner.db").await;
    // The runs that are written to are served: a message to a run that nobody serves WAITS (angzarr d6363c09), and nothing is quiet
    // while it does.
    runner.listen(&run).await;
    runner.listen(&format!("{child}.1")).await;
    let lock = world.take(&person);
    runner.connected(&person, &run, pid()).await;
    quiet(&node).await;
    // The child writes to the person's worker, which accepts it and posts it to its run.
    let asks = NatsAsks::new(world.nats().client().await, &child);
    asks.send_message(
        "m1".to_owned(),
        SendMessage {
            to: person.clone(),
            text: "check the tests".to_owned(),
            way: 1,
        },
    )
    .await
    .expect("sent");
    quiet(&node).await;
    // The agent took it and began its turn; the runner kept that, and was killed before it could say so to the daemon.
    let id = daemon_app::core::agent_call(&child, "m1");
    let mut kept = vec![MessageHandedOver {
        message: id.clone(),
        way: words::domain::Way::Wake,
        following: Vec::new(),
    }
    .into()];
    if began_the_turn {
        kept.push(TurnStarted { messages: vec![id] }.into());
    }
    world.records.hold(kept);
    drop(lock);
    wait_for_event(&node, &person, "RunEnded", 1).await;
    quiet(&node).await;
    let told: Vec<String> = worker_events(&node, &child)
        .await
        .iter()
        .filter_map(|e| match e {
            worker::domain::WorkerEvent::MessageAccepted(m) if m.text.from == "ctxloom" => {
                Some(m.text.text.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].contains("check the tests") && told[0].contains("lost"),
        "{}",
        told[0]
    );
    runner.shutdown().await;
    node.shutdown().await;
}
