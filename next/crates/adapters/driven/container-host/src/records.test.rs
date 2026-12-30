//! The record is a file for each run, in the names of OpenTelemetry's semantic conventions.

#![allow(
    clippy::disallowed_methods,
    reason = "the test damages the file of its own temporary tree on the disk, as a disk or a person could"
)]

use std::sync::Arc;

use container_ports::{Connection, ConnectionRecords, Outcome};
use file_system::{Fs, Rooted};
use serde_json::Value;

use super::FileRecords;

fn connection(id: &str, outcome: Outcome) -> Connection {
    Connection {
        id: id.to_owned(),
        server_address: "crates.io".to_owned(),
        server_port: Some(443),
        peer_address: None,
        transport: "tcp",
        protocol: None,
        start: "2026-12-30T03:07:03Z".to_owned(),
        end: None,
        outcome,
        error_type: None,
        bytes_in: None,
        bytes_out: None,
    }
}

fn read(fs: &Rooted) -> Vec<Value> {
    fs.read_to_string(&os::fixture("/rec/run1.jsonl"))
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn a_connection_is_a_line_with_the_names_of_the_semantic_conventions() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let records = FileRecords::new(fs.clone(), os::fixture("/rec"));
    let mut closed = connection("a", Outcome::Allowed);
    closed.peer_address = Some("104.20.23.154".into());
    closed.end = Some("2026-12-30T03:07:04Z".into());
    closed.bytes_in = Some(10);
    closed.bytes_out = Some(20);
    let mut refused = connection("b", Outcome::Refused);
    refused.server_address = "192.168.1.1".into();
    refused.error_type = Some("private_range".into());
    records.keep("run1", &[closed, refused]).unwrap();

    let lines = read(&fs);
    assert_eq!(lines.len(), 2);
    let a = &lines[0];
    assert_eq!(a["server.address"], "crates.io");
    assert_eq!(a["server.port"], 443);
    assert_eq!(a["network.peer.address"], "104.20.23.154");
    assert_eq!(a["network.transport"], "tcp");
    assert_eq!(a["ctxloom.outcome"], "allowed");
    assert_eq!(a["end_time"], "2026-12-30T03:07:04Z");
    assert_eq!(a["ctxloom.bytes_out"], 20);
    assert_eq!(a["ctxloom.run"], "run1");
    assert!(a.get("error.type").is_none());
    assert_eq!(lines[1]["ctxloom.outcome"], "refused");
    assert_eq!(lines[1]["error.type"], "private_range");
}

#[test]
fn a_connection_that_was_open_is_replaced_by_its_closed_one_and_not_added_twice() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let records = FileRecords::new(fs.clone(), os::fixture("/rec"));
    records
        .keep("run1", &[connection("a", Outcome::Allowed)])
        .unwrap();
    let mut closed = connection("a", Outcome::Allowed);
    closed.end = Some("later".into());
    records
        .keep("run1", &[closed, connection("b", Outcome::Allowed)])
        .unwrap();
    let lines = read(&fs);
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0]["end_time"], "later");
}

#[test]
fn a_run_that_is_no_file_name_is_refused() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let records = FileRecords::new(fs, os::fixture("/rec"));
    assert!(records.keep("../x", &[]).is_err());
    assert!(records.keep("", &[]).is_err());
}

#[test]
fn a_record_that_cannot_be_read_is_never_overwritten() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let records = FileRecords::new(fs.clone(), os::fixture("/rec"));
    records
        .keep("run1", &[connection("a", Outcome::Allowed)])
        .unwrap();
    // A byte that is no text, in the middle of what was kept.
    let path =
        std::fs::canonicalize(fs.real_path(&os::fixture("/rec/run1.jsonl")).unwrap()).unwrap();
    let mut bytes = std::fs::read(&path).unwrap();
    bytes.extend_from_slice(b"\xff\xfe not text\n");
    std::fs::write(&path, &bytes).unwrap();
    let refused = records.keep("run1", &[connection("b", Outcome::Allowed)]);
    assert!(refused.is_err());
    assert_eq!(
        std::fs::read(&path).unwrap(),
        bytes,
        "what was there is as it was"
    );
    // A line that is no JSON is the same: it is not dropped in silence.
    std::fs::write(&path, b"{\"id\":\"a\"}\nnot json\n").unwrap();
    assert!(records
        .keep("run1", &[connection("b", Outcome::Allowed)])
        .is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"{\"id\":\"a\"}\nnot json\n");
}

#[test]
fn only_a_record_that_is_not_there_is_an_empty_one() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let records = FileRecords::new(fs.clone(), os::fixture("/rec"));
    records
        .keep("fresh", &[connection("a", Outcome::Allowed)])
        .unwrap();
    assert!(fs.exists(&os::fixture("/rec/fresh.jsonl")).unwrap_or(false));
}

#[test]
fn a_record_is_bounded_and_what_is_left_out_is_counted_and_said_in_the_record() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let records = FileRecords::with_limit(fs.clone(), os::fixture("/rec"), 3);
    let many: Vec<Connection> = (0..5)
        .map(|n| connection(&format!("c{n}"), Outcome::Refused))
        .collect();
    records.keep("run1", &many).unwrap();
    let lines = read(&fs);
    assert_eq!(
        lines.len(),
        4,
        "three connections and the line that says what was left out"
    );
    assert_eq!(lines[3]["ctxloom.omitted_connections"], 2);
    // Another read adds to the count; one that is kept already is still replaced, not counted.
    let mut again = connection("c0", Outcome::Refused);
    again.end = Some("later".into());
    records
        .keep("run1", &[again, connection("c9", Outcome::Refused)])
        .unwrap();
    let lines = read(&fs);
    assert_eq!(lines.len(), 4);
    assert_eq!(lines[0]["end_time"], "later");
    assert_eq!(lines[3]["ctxloom.omitted_connections"], 3);
}

#[test]
fn the_same_connections_left_out_are_counted_once_however_often_the_log_is_read() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let records = FileRecords::with_limit(fs.clone(), os::fixture("/rec"), 3);
    let many: Vec<Connection> = (0..5)
        .map(|n| connection(&format!("c{n}"), Outcome::Refused))
        .collect();
    // The proxy's log is read again and again, and each time it holds the same connections and some more.
    for _ in 0..3 {
        records.keep("run1", &many).unwrap();
    }
    assert_eq!(read(&fs)[3]["ctxloom.omitted_connections"], 2);
    let mut more = many.clone();
    more.push(connection("c5", Outcome::Refused));
    records.keep("run1", &more).unwrap();
    records.keep("run1", &more).unwrap();
    assert_eq!(read(&fs)[3]["ctxloom.omitted_connections"], 3);
}

#[test]
fn a_name_of_any_length_is_kept_cut_at_253_characters_with_a_mark() {
    let fs = Arc::new(Rooted::temp().unwrap());
    let records = FileRecords::new(fs.clone(), os::fixture("/rec"));
    let mut long = connection("a", Outcome::Refused);
    long.server_address = "x".repeat(5000);
    records.keep("run1", &[long]).unwrap();
    let name = read(&fs)[0]["server.address"].as_str().unwrap().to_owned();
    assert_eq!(name.len(), 253 + "[cut]".len());
    assert!(name.ends_with("[cut]"));
}
