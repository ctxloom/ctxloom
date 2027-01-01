//! A way for a test to open a child in the real daemon, which has no tool of an orchestrator's agent that opens one yet: when the daemon
//! starts (and only in a build for tests, and only with a test home) it reads `open-child.json` of the test home once and opens what it
//! names, through the application, as the tool will: an orchestrator that works in `directory`, and a child of it in the same one.

#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "a way for a test only: it reads a file of the test home"
)]

use std::time::Duration;

use angzarr_embedded::markup::AggregateRoot as _;
use angzarr_embedded::v1::Uuid;
use daemon_node::new_core::NewCore;
use words_v2::domain::{Kind, Message, Urgency};
use worker_v2::domain::{WorkerClient, WorkerRoot};

const LIMIT: Duration = Duration::from_secs(10);

fn message(id: &str, text: &str, from: &str) -> Message {
    Message {
        id: id.into(),
        text: text.into(),
        urgency: Urgency::Wake,
        from: from.into(),
        accepted: angzarr_embedded::Timestamp::constant(1, 0),
        may_wake: true,
        place: 0,
    }
}

/// Opens what the file of the test home names, if there is one.
pub async fn open(core: &NewCore) {
    let Ok(home) = std::env::var(worker_test_support::TEST_HOME_VARIABLE) else {
        return;
    };
    let Ok(text) = std::fs::read_to_string(std::path::Path::new(&home).join("open-child.json"))
    else {
        return;
    };
    let Ok(wanted) = serde_json::from_str::<serde_json::Value>(&text) else {
        return;
    };
    let field = |name: &str| wanted[name].as_str().unwrap_or_default().to_owned();
    let (boss, child, directory) = (field("orchestrator"), field("child"), field("directory"));
    let root = |name: &str| WorkerRoot::of(Uuid::from_bytes(worker_rules::worker_root(name)));
    let _ = WorkerClient::new(core.app())
        .open_worker(root(&boss))
        .name(boss.clone())
        .kind(Kind::Child)
        .role(field("role"))
        .orchestrator("boss".to_owned())
        .orchestrator_in_container(false)
        .project(directory.clone())
        .title(String::new())
        .message(message("m0", "", "boss"))
        .has_message(false)
        .directory(directory)
        .commit(String::new())
        .may_miss(false)
        .role_exists(true)
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([1; 16])).within(LIMIT))
        .await;
    let _ = WorkerClient::new(core.app())
        .open_child(root(&boss))
        .name(child.clone())
        .role(field("role"))
        .message(message("first", &field("text"), &boss))
        .title(String::new())
        .commit(String::new())
        .same_directory(true)
        .may_miss(false)
        .role_exists(true)
        .send_with(angzarr_embedded::SendOptions::new(Uuid::from_bytes([2; 16])).within(LIMIT))
        .await;
}
