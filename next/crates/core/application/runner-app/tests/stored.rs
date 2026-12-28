//! A run's store as the build before the move to angzarr aa12756 wrote it (`mvp-88e9f4055-run.db`, a child's run in the acceptance
//! scenario RUN-PLACE-002), opened by the runner of this build: the record is read and gone on with, and a message that was pending
//! in the file is given to the agent once.

mod support;

use std::path::{Path, PathBuf};

use angzarr_embedded::angzarr_proto_transport_distributed::v1::catch_up_request::Scope;
use angzarr_embedded::angzarr_proto_transport_distributed::v1::CatchUpBehind;
use angzarr_store_sqlite::sqlx::sqlite::SqliteConnectOptions;
use angzarr_store_sqlite::sqlx::{self, Connection as _, SqliteConnection};
use support::{command, open, root, text, uuid};
use test_dir::TestDir;
use words::domain::Way;
use worker_ports::{Process, RunRecord as _, Seen};

/// A copy of the older run's file in `dir`, its stream keyed by the root that the tests' rig reads (a root is a key of the stream; the
/// pages are not touched), and cut to its first `keep` events, with every cursor at `next` but the feeder's, which is at `feeder`.
#[expect(
    clippy::disallowed_methods,
    reason = "a test copies a fixture into a directory of its own"
)]
async fn older_run(dir: &TestDir, keep: i64, next: i64, feeder: i64) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../adapters/driven/run-records/tests/fixtures/mvp-88e9f4055-run.db");
    let file = dir.path().join("run.db");
    std::fs::copy(from, &file).expect("a copy of the fixture");
    let mut db = SqliteConnection::connect_with(&SqliteConnectOptions::new().filename(&file))
        .await
        .expect("the file opens");
    let root = uuid().to_bytes().expect("sixteen bytes").to_vec();
    for table in [
        "UPDATE events SET root = ?",
        "UPDATE positions SET root = ?",
    ] {
        sqlx::query(table)
            .bind(root.clone())
            .execute(&mut db)
            .await
            .expect("the key is changed");
    }
    sqlx::query("DELETE FROM events WHERE sequence >= ?")
        .bind(keep)
        .execute(&mut db)
        .await
        .expect("the stream is cut");
    sqlx::query("UPDATE positions SET next = ?")
        .bind(next)
        .execute(&mut db)
        .await
        .expect("the cursors are set");
    sqlx::query("UPDATE positions SET next = ? WHERE handler = 'reactor-feeder'")
        .bind(feeder)
        .execute(&mut db)
        .await
        .expect("the feeder's cursor is set");
    db.close().await.expect("closed");
    file
}

fn conversation() -> Seen {
    Seen::AgentStarted {
        conversation: "c1".into(),
        process: Process {
            pid: 7,
            started: "t".into(),
            place: String::new(),
        },
    }
}

/// What the runner does at its start: every component of its own looks behind, and what was recorded and not handled is handled.
async fn catch_up(app: &support::Shop) {
    for (component, _) in runner_app::descriptors::DESCRIPTORS {
        let behind = Scope::Behind(CatchUpBehind { aggregate: None });
        if let Ok(mut done) = app.catch_up(&(), component, behind).await {
            while done.next().await.is_some() {}
        }
    }
}

const LIMIT: std::time::Duration = std::time::Duration::from_secs(20);

/// The run as the build before the move recorded it (RunBegun, AgentStarted, m1 handed over, its turn begun, m2 posted, its turn
/// ended), opened by this build: all of it reads, nothing recorded is done again, and a message posted after it
/// goes on from there.
#[tokio::test(flavor = "multi_thread")]
async fn the_run_of_the_build_before_the_move_is_read_and_gone_on_with_and_nothing_is_done_again() {
    let dir = TestDir::new("runner-stored");
    let file = older_run(&dir, 7, 7, 7).await;
    let rig = open(&file, true).await;
    rig.handling.began();
    rig.facts.tell(conversation()).await.expect("recorded");
    catch_up(&rig.app).await;
    rig.quiet().await;
    let before = rig.names().await;
    assert_eq!(before.len(), 7, "{before:?}");
    assert!(
        rig.body.handed.lock().unwrap().is_empty() && rig.body.started.lock().unwrap().is_empty(),
        "the record says what is done, and nothing is done twice"
    );
    rig.client()
        .post_message(root())
        .text(text("m3", Way::Wake))
        .send(command(3), LIMIT)
        .await
        .expect("a message is posted to the record of the build before the move");
    rig.quiet().await;
    rig.body
        .wait("the hand-over", |b| !b.handed.lock().unwrap().is_empty());
    let handed = rig.body.handed.lock().unwrap().clone();
    assert_eq!(handed.len(), 1, "{handed:?}");
    assert!(
        handed[0].text.contains("words of m3"),
        "{:?}",
        handed[0].text
    );
    assert_eq!(
        rig.names().await[..7],
        before[..],
        "what was there is as it was"
    );
    rig.app.shutdown(LIMIT).await;
}

/// A message that was posted and not yet handed over when the runner was killed is given to the agent once, by this build, and not
/// again by the one after it.
#[tokio::test(flavor = "multi_thread")]
async fn a_message_pending_in_the_older_run_is_given_to_the_agent_once() {
    let dir = TestDir::new("runner-stored-pending");
    let file = older_run(&dir, 7, 7, 4).await;
    let rig = open(&file, true).await;
    rig.handling.began();
    // The agent of this process is ready, as the life of the process tells when it has started its agent.
    rig.facts.tell(conversation()).await.expect("recorded");
    catch_up(&rig.app).await;
    rig.quiet().await;
    rig.body
        .wait("the hand-over", |b| !b.handed.lock().unwrap().is_empty());
    rig.quiet().await;
    let handed = rig.body.handed.lock().unwrap().clone();
    assert_eq!(handed.len(), 1, "{handed:?}");
    assert!(
        handed[0].text.contains("now the docs"),
        "{:?}",
        handed[0].text
    );
    assert_eq!(rig.names().await.last(), Some(&"MessageHandedOver"));
    rig.app.shutdown(LIMIT).await;
    drop(rig);
    let again = open(&file, true).await;
    again.handling.began();
    again.facts.tell(conversation()).await.expect("recorded");
    catch_up(&again.app).await;
    again.quiet().await;
    assert!(again.body.handed.lock().unwrap().is_empty(), "not again");
    again.app.shutdown(LIMIT).await;
}
