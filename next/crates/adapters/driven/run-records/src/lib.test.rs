use angzarr_ports::contract::page;
use angzarr_ports::{Append, EventStore as _, Write};
use angzarr_store_sqlite::{connect, SqliteStore};
use test_dir::TestDir;

use super::*;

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
    let root = Uuid::from_bytes(seat_ports::run_root(run));
    store
        .write(Write {
            owner: "run",
            events: Some(Append {
                stream: StreamRef::main("run", root),
                expected: 0,
                pages,
                snapshot: None,
            }),
            marks: &[],
            failure: None,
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
        .pages(&SeatName::from("s"), "s.1")
        .await
        .expect("read")
        .expect("a record");
    let written = pages(3);
    let read = decoded(&read);
    assert_eq!(read.len(), 3);
    for (read, written) in read.iter().zip(&written) {
        assert_eq!(read.sequence, written.sequence);
        assert_eq!(read.body, written.body);
    }
    // Read again, it is the same: reading writes no event, and the file's own checkpoint of what the writer left in its log is not a change of the record.
    let again = records
        .pages(&SeatName::from("s"), "s.1")
        .await
        .expect("read")
        .expect("a record");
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
        .pages(&SeatName::from("s"), "s.1")
        .await
        .expect("read")
        .expect("a file");
    assert!(read.is_empty());
}

/// A run with no record file has no record: not an error.
#[tokio::test]
async fn a_run_without_a_file_has_no_record() {
    let records = FileRunRecords::new(Box::new(|_, _| None));
    assert_eq!(records.pages(&SeatName::from("s"), "s.1").await, Ok(None));
    let records = FileRunRecords::new(Box::new(|_, _| Some("/nonexistent/run.db".into())));
    assert_eq!(records.pages(&SeatName::from("s"), "s.1").await, Ok(None));
}
