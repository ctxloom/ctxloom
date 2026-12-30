//! The record is a file for each run, in the names of OpenTelemetry's semantic conventions.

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
