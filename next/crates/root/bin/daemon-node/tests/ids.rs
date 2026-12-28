//! An id of a message or a call counts for its sender only: two senders with one id are two messages, an agent can neither use up
//! nor repeat another's, and the same sender with the same id and other words is refused (the same words are the same message).

mod common;

use common::*;
use runner_wire::wire::{OpenChild, SendMessage};
use runner_wire::{AskError, Refusal, RunnerAsks as _};
use runner_wire_nats::NatsAsks;
use worker_ports::{CallId, PersonFailure, PersonKeeper as _, Refusal as Said, SendTo, Way};

fn sending(worker: &str, text: &str) -> SendTo {
    SendTo {
        worker: worker.into(),
        way: Way::Wake,
        text: text.to_owned(),
    }
}

async fn person_sends(node: &Node, id: &str, to: &str, text: &str) -> Result<(), PersonFailure> {
    let keeper = node.daemon().keeper();
    let (id, to, text) = (CallId::from(id), to.to_owned(), text.to_owned());
    node.on(async move { keeper.send(id, sending(&to, &text)).await.map(drop) })
        .await
}

fn texts_of(events: &[worker::domain::WorkerEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            worker::domain::WorkerEvent::MessageAccepted(m) => Some(m.text.text.clone()),
            _ => None,
        })
        .collect()
}

fn send_message(to: &str, text: &str) -> SendMessage {
    SendMessage {
        to: to.to_owned(),
        text: text.to_owned(),
        way: 0,
    }
}

/// The person and two agents each send under the id "same": three messages, none lost to another's id.
#[tokio::test(flavor = "multi_thread")]
async fn two_senders_with_one_id_are_two_messages() {
    let world = World::new("ids-two-senders");
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let (other, _) = open_terminal(&node, "other", "planner").await;
    let child = open_child(&world, &boss, "c1", "dev").await;
    person_sends(&node, "same", &child, "from the person")
        .await
        .expect("sent");
    for (worker, text) in [(&boss, "from the boss"), (&other, "from the other")] {
        NatsAsks::new(world.nats().client().await, worker)
            .send_message("same".to_owned(), send_message(&child, text))
            .await
            .expect("sent");
    }
    let texts = texts_of(&worker_events(&node, &child).await);
    for want in ["from the person", "from the boss", "from the other"] {
        assert!(texts.iter().any(|t| t == want), "{want} is lost: {texts:?}");
    }
    // The same message to another worker under the same id is a message there too.
    let (second, _) = open_terminal(&node, "second", "planner").await;
    person_sends(&node, "same", &second, "from the person")
        .await
        .expect("sent to the second worker as well");
    assert!(texts_of(&worker_events(&node, &second).await).contains(&"from the person".to_owned()));
    node.shutdown().await;
}

/// The same sender, the same id: the same words are the same message, other words are refused and say so.
#[tokio::test(flavor = "multi_thread")]
async fn the_same_id_with_the_same_words_is_one_message_and_with_other_words_is_refused() {
    let world = World::new("ids-same-sender");
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let child = open_child(&world, &boss, "c1", "dev").await;
    person_sends(&node, "m1", &child, "first")
        .await
        .expect("sent");
    person_sends(&node, "m1", &child, "first")
        .await
        .expect("a repeat is the same message");
    let refused = person_sends(&node, "m1", &child, "other words").await;
    assert!(
        matches!(&refused, Err(PersonFailure::Refused(Said::IdUsed { id })) if id == "m1"),
        "{refused:?}"
    );
    let texts = texts_of(&worker_events(&node, &child).await);
    assert_eq!(texts.iter().filter(|t| *t == "first").count(), 1);
    assert!(!texts.iter().any(|t| t == "other words"), "{texts:?}");
    // An agent too.
    let asks = NatsAsks::new(world.nats().client().await, &boss);
    asks.send_message("a1".to_owned(), send_message(&child, "one"))
        .await
        .expect("sent");
    let refused = asks
        .send_message("a1".to_owned(), send_message(&child, "two"))
        .await;
    assert!(
        matches!(&refused, Err(AskError::Refused(Refusal::IdUsed { id })) if id == "a1"),
        "{refused:?}"
    );
    node.shutdown().await;
}

/// An agent that repeats another's launch id gets a child of its own, not the other's; the same agent with the same id and another
/// task is refused, and nothing is made for it.
#[tokio::test(flavor = "multi_thread")]
async fn a_launch_id_is_the_launching_workers_own() {
    let world = World::new("ids-launch");
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let (other, _) = open_terminal(&node, "other", "planner").await;
    let ask = |task: &str| OpenChild {
        role: "dev".to_owned(),
        task: task.to_owned(),
        directory: String::new(),
    };
    let mine = NatsAsks::new(world.nats().client().await, &boss);
    let theirs = NatsAsks::new(world.nats().client().await, &other);
    let first = mine
        .open_child("launch".to_owned(), ask("a task"))
        .await
        .expect("opened")
        .worker;
    let again = mine
        .open_child("launch".to_owned(), ask("a task"))
        .await
        .expect("a repeat")
        .worker;
    assert_eq!(
        first, again,
        "the same sender, the same words: the same child"
    );
    let stolen = theirs
        .open_child("launch".to_owned(), ask("another task"))
        .await
        .expect("opened")
        .worker;
    assert_ne!(first, stolen, "another sender's id is another launch");
    let made = world.trees.made().len();
    let refused = mine
        .open_child("launch".to_owned(), ask("other words"))
        .await;
    assert!(
        matches!(&refused, Err(AskError::Refused(Refusal::IdUsed { id })) if id == "launch"),
        "{refused:?}"
    );
    assert_eq!(world.trees.made().len(), made);
    node.shutdown().await;
}
