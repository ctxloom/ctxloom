//! What the daemon is told of a role at its admission (what was held back, what is not given) reaches the person in the answer to the
//! opening, one thing to a line, and a role with nothing to say adds nothing.

mod common;

use common::*;
use worker_ports::{CallId, OpenWorker, PersonKeeper as _};

async fn notes_of(node: &Node, role: &str, call: &str) -> Vec<String> {
    let keeper = node.daemon().keeper();
    let (role, call) = (role.to_owned(), call.to_owned());
    node.on(async move {
        keeper
            .open_worker(
                CallId::from(call),
                OpenWorker {
                    role,
                    title: None,
                    directory: "/work/project".into(),
                    one_off: None,
                    degraded: false,
                },
            )
            .await
    })
    .await
    .expect("opened")
    .notes
}

#[tokio::test(flavor = "multi_thread")]
async fn the_notes_of_an_admission_reach_the_person_in_the_answer_to_the_opening() {
    let world = World::new("library-notes");
    let node = world.start().await;
    assert_eq!(
        notes_of(&node, "noted", "one").await,
        ["the project is not trusted"]
    );
    assert!(notes_of(&node, "planner", "two").await.is_empty());
    node.shutdown().await;
}
