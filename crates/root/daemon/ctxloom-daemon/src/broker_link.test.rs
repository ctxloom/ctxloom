//! The daemon's link to a real nats-server: connected from the record,
//! reconnected by the client alone when the broker restarts on its address,
//! nothing made on the broker, and none where the home has no broker.

use std::time::{Duration, Instant};

use ctxloom_compose::daemon::broker_files::{BrokerRecord, BROKER_FORMAT};
use ctxloom_compose::daemon::files::DaemonFiles;
use ctxloom_compose::fixtures::{self, NatsFixture};
use daemon_api::BrokerLinks;

use super::{connect, PREFIX, STREAM};

const TOKEN: &str = "the-token";

fn home() -> (file_system::Rooted, DaemonFiles, std::path::PathBuf) {
    let root = fixtures::root();
    let dir = root.root().join("broker");
    let files = DaemonFiles::new(fixtures::fs(), &root.root().join("home/.ctxloom"));
    (root, files, dir)
}

fn publish(files: &DaemonFiles, url: &str, token: &str) {
    files
        .publish_broker(&BrokerRecord {
            format: BROKER_FORMAT,
            url: url.to_string(),
            token: token.to_string(),
            version: "v2.14.10".to_string(),
        })
        .expect("published");
}

/// Wait until the link says `connected`, or fail.
async fn until_connected(link: &dyn BrokerLinks, connected: bool) -> daemon_proto::v1::BrokerLink {
    let started = Instant::now();
    loop {
        let said = link.link().expect("a link");
        if said.connected == connected {
            return said;
        }
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "never connected={connected}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// With the record of a running broker the daemon connects with its token and
/// says where, since when, and the names ctxloom gave its stream and
/// subjects; the transport is built with those names.
#[tokio::test]
async fn test_a_record_of_a_running_broker_is_connected_with_ctxloom_names() {
    let (_root, files, dir) = home();
    let broker = NatsFixture::start(&dir, TOKEN, None);
    publish(&files, &broker.url, TOKEN);
    let link = connect(&files, true).await.expect("a link");
    let said = until_connected(link.as_ref(), true).await;
    assert_eq!(said.url, broker.url);
    assert!(said.since.is_some(), "since it connected");
    assert_eq!(
        (said.stream.as_str(), said.prefix.as_str()),
        (STREAM, PREFIX)
    );
    let settings = link.transport().settings();
    assert_eq!(
        (settings.stream.as_str(), settings.prefix.as_str()),
        (STREAM, PREFIX)
    );
    assert_ne!(STREAM, "ANGZARR", "not angzarr's default");
}

/// The link makes nothing on the broker: no stream, no subscription, so
/// nothing is subscribers' history.
#[tokio::test]
async fn test_the_link_makes_no_stream_and_publishes_nothing() {
    let (_root, files, dir) = home();
    let broker = NatsFixture::start(&dir, TOKEN, None);
    publish(&files, &broker.url, TOKEN);
    let link = connect(&files, true).await.expect("a link");
    until_connected(link.as_ref(), true).await;
    let watcher = async_nats::ConnectOptions::with_token(TOKEN.to_string())
        .connect(&broker.url)
        .await
        .expect("a second client");
    let account = async_nats::jetstream::new(watcher)
        .query_account()
        .await
        .expect("account info");
    assert_eq!(account.streams, 0, "the link made no stream");
}

/// A broker that restarts on its address and token is reconnected by the
/// client alone: the link goes not-connected and then connected again.
#[tokio::test]
async fn test_a_restarted_broker_is_reconnected_without_reading_the_record_again() {
    let (_root, files, dir) = home();
    let mut broker = NatsFixture::start(&dir, TOKEN, None);
    publish(&files, &broker.url, TOKEN);
    let link = connect(&files, true).await.expect("a link");
    until_connected(link.as_ref(), true).await;
    broker.kill();
    until_connected(link.as_ref(), false).await;
    broker.restart();
    until_connected(link.as_ref(), true).await;
}

/// A record whose broker is not there gives a link that is not connected,
/// without failing or hanging the start: the daemon serves.
#[tokio::test]
async fn test_a_record_of_a_broker_that_is_not_there_is_a_link_not_connected() {
    let (_root, files, dir) = home();
    let mut broker = NatsFixture::start(&dir, TOKEN, None);
    let url = broker.url.clone();
    broker.kill();
    publish(&files, &url, TOKEN);
    let started = Instant::now();
    let link = connect(&files, true).await.expect("a link");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the start waited"
    );
    let said = link.link().expect("a link");
    assert!(!said.connected);
    assert!(said.since.is_none());
}

/// No record, or the switch off with a record left behind, is no link: the
/// daemon behaves exactly as today.
#[tokio::test]
async fn test_no_record_or_the_switch_off_is_no_link() {
    let (_root, files, dir) = home();
    assert!(connect(&files, true).await.is_none(), "no record");
    let broker = NatsFixture::start(&dir, TOKEN, None);
    publish(&files, &broker.url, TOKEN);
    assert!(connect(&files, false).await.is_none(), "the switch is off");
}

/// A wrong token is a link that never connects, not a failure of the start.
#[tokio::test]
async fn test_a_record_with_a_wrong_token_is_a_link_not_connected() {
    let (_root, files, dir) = home();
    let broker = NatsFixture::start(&dir, TOKEN, None);
    publish(&files, &broker.url, "not-the-token");
    let link = connect(&files, true).await.expect("a link");
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!link.link().expect("a link").connected);
}
