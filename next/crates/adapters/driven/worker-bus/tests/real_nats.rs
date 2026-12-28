//! The claims that are about the real `nats-server`: it takes the key, keeps JetStream where it was told, comes back on its
//! port, and drops a client that stops answering. Run on a port the system gives, in a directory of the test's own.
//!
//! The server is the pinned one, fetched by `just nats-server` into the repository's `target/nats-server/<version>/`;
//! without it these tests fail and say so, they do not pass by skipping.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use bearer_token::Token;
use file_system::Fs;
use test_dir::TestDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use worker_bus::{answers, Bus, Expected, KeyFile, Keys, Launch, Pings};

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

/// A started server, ended when this drops, whatever the test did. Its log goes to a pipe that the test reads (the server
/// says "Server is ready" on it once it takes clients): the pipe is held until the server is ended, so that a log line
/// is never written to a pipe nobody has.
struct Started {
    child: Child,
    log: BufReader<ChildStdout>,
}
impl Drop for Started {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Started {
    /// Blocks until the server's log says it is ready: the server tells, the test does not look.
    fn ready(&mut self) {
        let mut line = String::new();
        loop {
            line.clear();
            let read = self.log.read_line(&mut line).unwrap();
            assert!(read > 0, "the server ended before it was ready");
            if line.contains("Server is ready") {
                return;
            }
        }
    }
}

/// The server, its log (given on the command line, which wins over the config's) on a pipe of the test's.
fn start(launch: &Launch) -> Started {
    let mut child = Command::new(&launch.program)
        .args(&launch.args)
        .args(["-l", "/dev/stdout"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let log = BufReader::new(child.stdout.take().unwrap());
    Started { child, log }
}

/// The server that was just started takes clients: it said so, and the bus answers JetStream.
async fn up(server: &mut Started, url: &str, key: &Token) {
    server.ready();
    assert!(
        answers(url, key).await,
        "the bus did not answer once it was ready"
    );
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
    let dir = TestDir::new("worker-bus-real");
    let (bus, keys) = bus(dir.path(), Pings::default());
    let launch = bus.prepare().unwrap();
    let mut server = start(&launch);
    let key = keys.shared().unwrap();
    up(&mut server, &launch.url, &key).await;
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
    let dir = TestDir::new("worker-bus-real");
    let (bus, keys) = bus(dir.path(), Pings::default());
    let key = keys.shared().unwrap();
    let first = bus.prepare().unwrap();
    let mut server = start(&first);
    up(&mut server, &first.url, &key).await;
    drop(server);
    let second = bus.prepare().unwrap();
    assert_eq!(second.url, first.url);
    let mut server = start(&second);
    up(&mut server, &second.url, &key).await;
}

/// A client that takes the key, is told the server's ping, and then answers nothing (a runner frozen by a signal) is
/// dropped by the server on its own, within the time the pings say.
#[tokio::test]
async fn a_client_that_stops_answering_is_dropped() {
    let dir = TestDir::new("worker-bus-real");
    let pings = Pings {
        interval: Duration::from_secs(1),
        max_outstanding: 1,
    };
    let (bus, keys) = bus(dir.path(), pings);
    let launch = bus.prepare().unwrap();
    let mut server = start(&launch);
    let key = keys.shared().unwrap();
    up(&mut server, &launch.url, &key).await;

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
