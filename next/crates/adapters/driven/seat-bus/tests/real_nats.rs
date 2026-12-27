//! The claims that are about the real `nats-server`: it takes the key, keeps JetStream where it was told, comes back on its
//! port, and drops a client that stops answering. Run on a port the system gives, in a directory of the test's own.
//!
//! The server is the pinned one, fetched by `just nats-server` into the repository's `target/nats-server/<version>/`;
//! without it these tests fail and say so, they do not pass by skipping.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use bearer_token::Token;
use file_system::Fs;
use seat_bus::{answers, Bus, Expected, KeyFile, Keys, Launch, Pings};
use test_dir::TestDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

fn nats_server() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../../target/nats-server");
    let found = fs().read_dir(&root).ok().and_then(|entries| {
        entries
            .into_iter()
            .map(|e| root.join(e.name).join("nats-server"))
            .find(|p| fs().exists(p).unwrap_or(false))
    });
    found.unwrap_or_else(|| {
        panic!(
            "no nats-server under {}: run `just nats-server` first",
            root.display()
        )
    })
}

/// A started server, ended when this drops, whatever the test did.
struct Started(Child);
impl Drop for Started {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn start(launch: &Launch) -> Started {
    Started(
        Command::new(&launch.program)
            .args(&launch.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    )
}

/// Waits for the server that was just started to be up: a start, not a race the test is about.
async fn up(url: &str, key: &Token) {
    for _ in 0..200 {
        if answers(url, key).await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the bus did not come up");
}

fn bus(dir: &Path, pings: Pings) -> (Bus, Arc<KeyFile>) {
    let keys = Arc::new(KeyFile::new(fs(), &dir.join("bus").join("key")));
    (
        Bus::new(
            fs(),
            &nats_server(),
            &dir.join("bus"),
            keys.clone(),
            pings,
            Expected::pinned(),
        ),
        keys,
    )
}

/// The bus takes the shared key and no other, answers JetStream, and keeps its store in the data directory.
#[tokio::test]
async fn the_bus_takes_the_shared_key_only_and_keeps_jetstream_in_the_data_directory() {
    let dir = TestDir::new("seat-bus-real");
    let (bus, keys) = bus(dir.path(), Pings::default());
    let launch = bus.prepare().unwrap();
    let _server = start(&launch);
    let key = keys.shared().unwrap();
    up(&launch.url, &key).await;
    assert!(
        !answers(&launch.url, &Token::from_bytes([0; 32])).await,
        "another key is refused"
    );
    assert!(fs()
        .exists(&dir.path().join("bus").join("jetstream"))
        .unwrap());
}

/// A bus that was killed comes back on the same address with the same key, and its clients find it where they had it.
#[tokio::test]
async fn a_killed_bus_comes_back_on_the_same_address() {
    let dir = TestDir::new("seat-bus-real");
    let (bus, keys) = bus(dir.path(), Pings::default());
    let key = keys.shared().unwrap();
    let first = bus.prepare().unwrap();
    let server = start(&first);
    up(&first.url, &key).await;
    drop(server);
    let second = bus.prepare().unwrap();
    assert_eq!(second.url, first.url);
    let _server = start(&second);
    up(&second.url, &key).await;
}

/// A client that takes the key, is told the server's ping, and then answers nothing (a runner frozen by a signal) is
/// dropped by the server on its own, within the time the pings say.
#[tokio::test]
async fn a_client_that_stops_answering_is_dropped() {
    let dir = TestDir::new("seat-bus-real");
    let pings = Pings {
        interval: Duration::from_secs(1),
        max_outstanding: 1,
    };
    let (bus, keys) = bus(dir.path(), pings);
    let launch = bus.prepare().unwrap();
    let _server = start(&launch);
    let key = keys.shared().unwrap();
    up(&launch.url, &key).await;

    let addr = launch.url.trim_start_matches("nats://").to_string();
    let mut frozen = tokio::net::TcpStream::connect(&addr).await.unwrap();
    let connect = format!(
        "CONNECT {{\"verbose\":false,\"pedantic\":false,\"auth_token\":\"{}\",\"protocol\":1}}\r\nPING\r\n",
        &*key.to_text()
    );
    frozen.write_all(connect.as_bytes()).await.unwrap();
    // From here it answers none of the server's pings; the server closes the connection after the second.
    let mut heard = Vec::new();
    let closed = tokio::time::timeout(
        pings.drops_a_silent_client_within() + Duration::from_secs(5),
        frozen.read_to_end(&mut heard),
    )
    .await;
    assert!(
        closed.is_ok(),
        "the server kept a client that answers nothing"
    );
    assert!(String::from_utf8_lossy(&heard).contains("Stale Connection"));
}
