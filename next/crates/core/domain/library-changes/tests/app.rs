//! The record of a library's changes through a real `App` on a SQLite file: a change told twice is one record, a look that finds a
//! difference records it once as somebody else's, and no record holds a text.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the test is files and a runtime"
)]

use std::sync::Arc;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::{Cover, Uuid};
use angzarr_embedded::{Payload as _, Registry};
use angzarr_embedded_host::{App, TokioSpawn, TokioTime};
use angzarr_store_sqlite::{connect, SqliteStore};
use library_changes::default_library_changes::DefaultLibraryChanges;
use library_changes::domain::{
    Changed, File, LibraryChangesClient, LibraryChangesEvent, LibraryChangesRoot,
};
use test_dir::TestDir;

struct Node {
    app: Arc<App<Arc<SqliteStore>>>,
}

fn id() -> Uuid {
    Uuid::from_bytes(*uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, b"/work/.ctxloom").as_bytes())
}

fn root() -> LibraryChangesRoot {
    LibraryChangesRoot::of(id())
}

impl Node {
    async fn start(dir: &std::path::Path) -> Node {
        let connections = connect::to_write(&dir.join("daemon.db"), &connect::Settings::default())
            .await
            .expect("a store");
        let store = Arc::new(SqliteStore::over(connections));
        let mut registry = Registry::new();
        registry
            .with(library_changes::adapters::LibraryChanges(
                DefaultLibraryChanges::default(),
            ))
            .expect("the aggregate");
        let app = App::builder(store, registry, TokioTime::new())
            .spawn_on(Arc::new(TokioSpawn::current()))
            .start()
            .await
            .expect("the app");
        Node { app: Arc::new(app) }
    }

    fn client(&self) -> LibraryChangesClient {
        LibraryChangesClient::new(Arc::clone(&self.app))
    }

    async fn events(&self) -> Vec<LibraryChangesEvent> {
        let cover = Cover {
            aggregate: "library-changes".to_string(),
            root: Some(id()),
            edition: None,
        };
        self.app
            .events(&cover)
            .await
            .expect("the stream")
            .iter()
            .filter_map(angzarr_embedded::angzarr_router::page_event)
            .map(|any| LibraryChangesEvent::from_any(any).expect("decodes"))
            .collect()
    }

    async fn baseline(&self, files: &[(&str, &str)]) {
        let files = files
            .iter()
            .map(|(path, id)| File {
                path: (*path).to_string(),
                id: (*id).to_string(),
            })
            .collect();
        self.client()
            .baseline_library(root())
            .files(files)
            .send_with(
                angzarr_embedded::SendOptions::new("baseline")
                    .within(std::time::Duration::from_secs(10)),
            )
            .await
            .expect("baseline");
    }
}

fn recorded(events: &[LibraryChangesEvent]) -> Vec<(String, String)> {
    events
        .iter()
        .filter_map(|event| match event {
            LibraryChangesEvent::ChangeRecorded(r) => Some((r.by.clone(), r.files[0].file.clone())),
            LibraryChangesEvent::LibraryBaselined(_) => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_change_told_twice_is_one_record_and_is_ctxloom_s() {
    let dir = TestDir::new("library-changes-twice");
    let node = Node::start(dir.path()).await;
    node.baseline(&[("rules", "1")]).await;
    let files = || {
        vec![Changed {
            file: "rules".into(),
            before: "1".into(),
            after: "2".into(),
        }]
    };

    for call in ["first", "again"] {
        node.client()
            .record_change(root())
            .change("c1".to_string())
            .files(files())
            .send_with(
                angzarr_embedded::SendOptions::new(call).within(std::time::Duration::from_secs(10)),
            )
            .await
            .expect("told");
    }

    assert_eq!(
        recorded(&node.events().await),
        vec![("ctxloom".to_string(), "rules".to_string())]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn test_a_look_that_finds_a_difference_records_it_once_as_somebody_else_s() {
    let dir = TestDir::new("library-changes-look");
    let node = Node::start(dir.path()).await;
    node.baseline(&[("rules", "1")]).await;
    let seen = || {
        vec![File {
            path: "rules".into(),
            id: "9".into(),
        }]
    };

    for call in ["look-1", "look-2"] {
        node.client()
            .observe_library(root())
            .files(seen())
            .send_with(
                angzarr_embedded::SendOptions::new(call).within(std::time::Duration::from_secs(10)),
            )
            .await
            .expect("looked");
    }

    assert_eq!(
        recorded(&node.events().await),
        vec![("other".to_string(), "rules".to_string())]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn test_the_record_survives_the_daemon_and_still_knows_what_it_told() {
    let dir = TestDir::new("library-changes-restart");
    let first = Node::start(dir.path()).await;
    first.baseline(&[("rules", "1")]).await;
    first
        .client()
        .record_change(root())
        .change("c1".to_string())
        .files(vec![Changed {
            file: "rules".into(),
            before: "1".into(),
            after: "2".into(),
        }])
        .send_with(
            angzarr_embedded::SendOptions::new("first").within(std::time::Duration::from_secs(10)),
        )
        .await
        .expect("told");
    first.app.shutdown(std::time::Duration::ZERO).await;
    drop(first);

    let second = Node::start(dir.path()).await;
    // The command was killed after it told, and tells again at the next use, under another call id.
    second
        .client()
        .record_change(root())
        .change("c1".to_string())
        .files(vec![Changed {
            file: "rules".into(),
            before: "1".into(),
            after: "2".into(),
        }])
        .send_with(
            angzarr_embedded::SendOptions::new("next-use")
                .within(std::time::Duration::from_secs(10)),
        )
        .await
        .expect("told");

    assert_eq!(recorded(&second.events().await).len(), 1);
}
