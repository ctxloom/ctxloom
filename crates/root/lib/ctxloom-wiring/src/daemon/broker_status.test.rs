//! `daemon status` of the broker: each state, from the files, in text and
//! json.

use ctxloom_compose::daemon::broker_files::{BrokerRecord, BROKER_FORMAT};
use ctxloom_compose::daemon::files::DaemonFiles;
use ctxloom_compose::fixtures;

use super::BrokerStatus;

fn files() -> (file_system::Rooted, DaemonFiles) {
    let root = fixtures::root();
    let files = DaemonFiles::new(fixtures::fs(), &root.root().join("home/.ctxloom"));
    (root, files)
}

fn record() -> BrokerRecord {
    BrokerRecord {
        format: BROKER_FORMAT,
        url: "nats://127.0.0.1:4222".to_string(),
        token: "do-not-say-me".to_string(),
        version: "v2.14.10".to_string(),
    }
}

fn alive(_: u32) -> bool {
    true
}

/// A home with no supervisor, or whose supervisor has no broker, has none
/// to say.
#[test]
fn test_no_supervisor_or_no_broker_is_none() {
    let (_root, files) = files();
    assert_eq!(BrokerStatus::of(&files, true, &alive), None);
    files.record_broker_pid(4242).expect("recorded");
    assert_eq!(BrokerStatus::of(&files, false, &alive), None);
}

/// A broker with a process and no record has not answered yet: starting.
#[test]
fn test_a_process_with_no_record_is_starting() {
    let (_root, files) = files();
    files.record_broker_pid(4242).expect("recorded");
    let status = BrokerStatus::of(&files, true, &alive).expect("a broker");
    assert_eq!((status.state, status.process), ("starting", Some(4242)));
    assert!(
        status.text().contains("broker: starting (pid 4242)"),
        "{}",
        status.text()
    );
}

/// A broker with a live process and a record is ready: its pid, version and
/// address are said, and its token never is.
#[test]
fn test_a_process_with_a_record_is_ready_and_says_no_token() {
    let (_root, files) = files();
    files.record_broker_pid(4242).expect("recorded");
    files.publish_broker(&record()).expect("published");
    let status = BrokerStatus::of(&files, true, &alive).expect("a broker");
    assert_eq!(status.state, "ready");
    let text = status.text();
    for said in [
        "broker: ready",
        "pid 4242",
        "v2.14.10",
        "nats://127.0.0.1:4222",
    ] {
        assert!(text.contains(said), "{said} in {text}");
    }
    let json = serde_json::to_string(&status).expect("json");
    assert!(!json.contains("do-not-say-me") && !text.contains("do-not-say-me"));
    assert_eq!(
        serde_json::to_value(&status).expect("json"),
        serde_json::json!({
            "state": "ready", "process": 4242, "version": "v2.14.10",
            "url": "nats://127.0.0.1:4222"
        })
    );
}

/// A record whose process is gone is a broker waiting to be restarted (its
/// address stands for the restart).
#[test]
fn test_a_record_with_no_live_process_is_restarting() {
    let (_root, files) = files();
    files.publish_broker(&record()).expect("published");
    let status = BrokerStatus::of(&files, true, &alive).expect("a broker");
    assert_eq!((status.state, status.process), ("restarting", None));
    files.record_broker_pid(4242).expect("recorded");
    let status = BrokerStatus::of(&files, true, &|_| false).expect("a broker");
    assert_eq!(status.state, "restarting");
    assert!(
        status.text().contains("broker: restarting"),
        "{}",
        status.text()
    );
}

/// A give-up says its code and why, and that the daemon serves without a
/// live broker.
#[test]
fn test_a_give_up_says_its_code_and_why() {
    let (_root, files) = files();
    files
        .record_broker_gave_up(
            "ctxloom-wiring-broker-missing",
            "no nats-server at /l/nats-server",
        )
        .expect("recorded");
    let status = BrokerStatus::of(&files, true, &alive).expect("a broker");
    assert_eq!(status.state, "gave-up");
    assert_eq!(
        status.code.as_deref(),
        Some("ctxloom-wiring-broker-missing")
    );
    let text = status.text();
    for said in [
        "broker: gave up",
        "ctxloom-wiring-broker-missing",
        "no nats-server at /l/nats-server",
        "without a live broker",
    ] {
        assert!(text.contains(said), "{said} in {text}");
    }
}
