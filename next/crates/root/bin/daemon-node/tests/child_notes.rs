//! What the orchestrator of a child is told of how the child was opened stands in the answer of its tool, which it reads in the turn it
//! is in: no message of its own, and so no turn of the orchestrator that it did not ask for. A call that is repeated gets the same answer.

mod common;

use common::*;
use runner_wire::wire::OpenChild;
use runner_wire::RunnerAsks as _;
use runner_wire_nats::NatsAsks;

fn ask() -> OpenChild {
    OpenChild {
        role: "noted".to_owned(),
        task: "check the tests".to_owned(),
        directory: String::new(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_notes_of_a_start_are_in_the_answer_and_wake_the_orchestrator_for_no_turn() {
    let world = World::new("child-notes");
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let asks = NatsAsks::new(world.nats().client().await, &boss);
    let first = asks
        .open_child("launch-1".to_owned(), ask())
        .await
        .expect("opened");
    assert!(
        first
            .notes
            .iter()
            .any(|n| n.contains("the project is not trusted")),
        "{:?}",
        first.notes
    );
    // The same call, the same answer, notes included.
    let again = asks
        .open_child("launch-1".to_owned(), ask())
        .await
        .expect("opened");
    assert_eq!((again.worker, again.notes), (first.worker, first.notes));
    let app = std::sync::Arc::clone(&node.daemon().app);
    node.on(async move { app.quiet().await }).await;
    // Nothing of ctxloom's own was given to the orchestrator: no message, no wake.
    let messages: Vec<String> = worker_events(&node, &boss)
        .await
        .iter()
        .filter_map(|e| match e {
            worker::domain::WorkerEvent::MessageAccepted(m) if m.text.from == "ctxloom" => {
                Some(m.text.text.clone())
            }
            _ => None,
        })
        .collect();
    assert!(messages.is_empty(), "{messages:?}");
    node.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_note_of_the_folder_where_the_child_works_is_in_the_answer_of_the_launch() {
    // The child works in a worktree of its own, whose settings the yes did not show: the library can say so only when asked about that
    // folder, and the orchestrator reads it in the answer of its tool.
    let world = World::new("child-notes-worktree");
    let node = world.start().await;
    let (boss, _) = open_terminal(&node, "boss", "planner").await;
    let asks = NatsAsks::new(world.nats().client().await, &boss);

    let opened = asks
        .open_child(
            "launch-w".to_owned(),
            OpenChild {
                role: "worktreed".to_owned(),
                ..ask()
            },
        )
        .await
        .expect("opened");

    assert!(
        opened
            .notes
            .iter()
            .any(|n| n.contains("were not shown to you")),
        "{:?}",
        opened.notes
    );
    node.shutdown().await;
}
