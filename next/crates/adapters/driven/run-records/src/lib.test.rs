use angzarr_ports::contract::page;
use angzarr_ports::{Append, EventStore as _, Write};
use angzarr_store_sqlite::{connect, SqliteStore};
use test_dir::TestDir;

use super::*;

/// The pages of a record that is there.
fn held(record: Record) -> Vec<Vec<u8>> {
    match record {
        Record::Pages(pages) => pages,
        other => panic!("a record with pages, not {other:?}"),
    }
}

/// The pages that a run's record is made of, as angzarr's writer would record them.
fn pages(count: u8) -> Vec<EventPage> {
    (0..count).map(|n| page(u64::from(n), n + 1)).collect()
}

/// A run's record as angzarr's own store writes it: `pages` of `run`, in order, in a file of their own.
async fn made(file: &std::path::Path, run: &str, pages: &[EventPage]) {
    let connections = connect::to_write(file, &Settings::default())
        .await
        .expect("a store");
    let store = SqliteStore::over(connections);
    let root = Uuid::from_bytes(worker_ports::run_root(run));
    store
        .write(Write {
            owner: "run",
            events: Some(Append {
                stream: StreamRef::main("run", root),
                expected: 0,
                pages,
                snapshot: None,
                hearers: &[],
            }),
            marks: &[],
            failure: None,
            taken: &[],
            trace: None,
        })
        .await
        .expect("written");
}

fn decoded(read: &[Vec<u8>]) -> Vec<EventPage> {
    read.iter()
        .map(|bytes| EventPage::decode(bytes.as_slice()).expect("a page"))
        .collect()
}

/// What a runner recorded is read back in order, whole, as pages that decode; and a second reading finds the same.
#[tokio::test]
async fn a_record_is_read_in_order_and_left_as_it_was() {
    let dir = TestDir::new("run-records");
    let file = dir.path().join("run.db");
    made(&file, "s.1", &pages(3)).await;
    let at = file.clone();
    let records = FileRunRecords::new(Box::new(move |_, _| Some(at.clone())));
    let read = records
        .pages(&WorkerName::from("s"), "s.1", Runner::Gone)
        .await
        .map(held)
        .expect("read");
    let written = pages(3);
    let read = decoded(&read);
    assert_eq!(read.len(), 3);
    for (read, written) in read.iter().zip(&written) {
        assert_eq!(read.sequence, written.sequence);
        assert_eq!(read.body, written.body);
    }
    // Read again, it is the same: reading writes no event, and the file's own checkpoint of what the writer left in its log is not a change of the record.
    let again = records
        .pages(&WorkerName::from("s"), "s.1", Runner::Gone)
        .await
        .map(held)
        .expect("read");
    assert_eq!(decoded(&again), read);
}

/// The record of another run in the file is not this run's.
#[tokio::test]
async fn another_runs_stream_is_not_read() {
    let dir = TestDir::new("run-records-other");
    let file = dir.path().join("run.db");
    made(&file, "s.2", &pages(1)).await;
    let at = file.clone();
    let records = FileRunRecords::new(Box::new(move |_, _| Some(at.clone())));
    let read = records
        .pages(&WorkerName::from("s"), "s.1", Runner::Gone)
        .await
        .map(held)
        .expect("read");
    assert!(read.is_empty());
}

/// A run with no record file has no record: not an error.
#[tokio::test]
async fn a_run_without_a_file_has_no_record() {
    let records = FileRunRecords::new(Box::new(|_, _| None));
    assert_eq!(
        records
            .pages(&WorkerName::from("s"), "s.1", Runner::Gone)
            .await,
        Ok(Record::Absent)
    );
    let records = FileRunRecords::new(Box::new(|_, _| Some("/nonexistent/run.db".into())));
    assert_eq!(
        records
            .pages(&WorkerName::from("s"), "s.1", Runner::Gone)
            .await,
        Ok(Record::Absent)
    );
}

/// A record that a runner holds and writes to is read as it stands: the pages of the transactions that ended, whole, and nothing of one
/// that is open; and the writer is neither refused nor held up by the read (its busy wait is none here, so any wait is a refusal).
/// The file is angzarr's own, made by its open; the writer is a connection of the test's that holds a transaction open.
#[tokio::test]
async fn a_record_read_while_a_writer_has_a_transaction_open_shows_whole_turns_or_none() {
    use angzarr_store_sqlite::sqlx::sqlite::SqliteConnectOptions;
    use angzarr_store_sqlite::sqlx::{self, Connection as _};

    let dir = TestDir::new("run-records-live");
    let file = dir.path().join("run.db");
    // The turns, as angzarr's own store writes them.
    made(&file, "s.1", &pages(4)).await;
    let mut writer = sqlx::SqliteConnection::connect_with(
        &SqliteConnectOptions::new()
            .filename(&file)
            .busy_timeout(std::time::Duration::from_secs(10)),
    )
    .await
    .expect("a connection");
    // The second turn is held back: its rows, as the store wrote them, are taken out and put in again by the writer's open transaction.
    let later = sqlx::query_as::<_, (Vec<u8>, i64, Option<Vec<u8>>, Vec<u8>, i64)>(
        "SELECT root, sequence, command_id, page, wire FROM events WHERE sequence >= 2 ORDER BY sequence",
    )
    .fetch_all(&mut writer)
    .await
    .expect("rows");
    sqlx::query("DELETE FROM events WHERE sequence >= 2")
        .execute(&mut writer)
        .await
        .expect("held back");
    let put = |n: usize| {
        let (root, sequence, command_id, page, wire) = later[n].clone();
        sqlx::query(
            "INSERT INTO events (domain, edition, root, sequence, command_id, page, wire) VALUES ('run', '', ?, ?, ?, ?, ?)",
        )
        .bind(root)
        .bind(sequence)
        .bind(command_id)
        .bind(page)
        .bind(wire)
    };
    let at = file.clone();
    let records = FileRunRecords::new(Box::new(move |_, _| Some(at.clone())));
    let read = || async {
        let read = records
            .pages(&WorkerName::from("s"), "s.1", Runner::Lives)
            .await
            .map(held)
            .expect("read");
        read.len()
    };
    assert_eq!(read().await, 2);
    // From here the writer waits for nothing: any wait that a read caused would be its refusal. (Until here it waited for the
    // store that made the file to let go of it.)
    sqlx::query("PRAGMA busy_timeout = 0")
        .execute(&mut writer)
        .await
        .expect("no wait");
    // A turn that is open: its first page is written, the reader comes, then its second.
    let mut turn = writer.begin().await.expect("begin");
    put(0).execute(&mut *turn).await.expect("row");
    assert_eq!(read().await, 2);
    put(1)
        .execute(&mut *turn)
        .await
        .expect("the writer is not refused by a read");
    assert_eq!(read().await, 2);
    turn.commit()
        .await
        .expect("the writer's commit is not refused by a read");
    assert_eq!(read().await, 4);
    writer.close().await.expect("closed");
}
