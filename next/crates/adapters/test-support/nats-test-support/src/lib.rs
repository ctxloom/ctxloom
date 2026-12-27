//! The real `nats-server` for a test: the one `just nats-server` fetched into the repository's `target/nats-server/`, started
//! on a port that it chose itself and says in its log, with a token and a JetStream store of the test's own directory, and killed when this value
//! drops, however the test ended. A test that finds no server fails and says what to run; it never passes by skipping.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};

use file_system::{Fs, Os, Perms};

/// The port in the server's configuration with which it chooses a free one itself. A port that the test looked for and let go
/// again could be another test's by the time the server takes it.
const CHOOSE: &str = "-1";
/// Before the address that the server says it listens on.
const LISTENING: &str = "Listening for client connections on ";

/// The token of every test server. Not a secret: the server listens on the loopback for the length of one test.
const TOKEN: &str = "test-token-not-a-secret";

fn fs() -> Os {
    Os::new(os::host(), Path::new("/")).expect("the real file system")
}

/// The `nats-server` that `just nats-server` fetched.
fn program() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../../target/nats-server");
    let fs = fs();
    let found = fs.read_dir(&root).ok().and_then(|entries| {
        entries
            .into_iter()
            .map(|e| root.join(e.name).join("nats-server"))
            .find(|p| fs.exists(p).unwrap_or(false))
    });
    found.unwrap_or_else(|| {
        panic!(
            "no nats-server under {}: run `just nats-server` first",
            root.display()
        )
    })
}

/// A running server of one test.
pub struct NatsServer {
    child: Child,
    // Held, so that the server's log has a reader until it ends.
    _log: BufReader<ChildStdout>,
    pub url: String,
    dir: PathBuf,
}

impl NatsServer {
    /// Starts a server whose files are under `dir` (a directory of the test's own) and waits until it takes clients.
    /// What it was started on again is the same port, so that a restart of it is found where it was ([`NatsServer::restart`]).
    pub fn start(dir: &Path) -> NatsServer {
        Self::start_on(dir, CHOOSE)
    }

    fn start_on(dir: &Path, port: &str) -> NatsServer {
        let fs = fs();
        fs.create_dir_all(dir, os::Mode::from_bits(0o700))
            .expect("the server's directory");
        let conf = dir.join("nats.conf");
        let text = format!(
            "host: \"127.0.0.1\"\nport: {port}\nauthorization {{\n  token: \"{TOKEN}\"\n}}\njetstream {{\n  store_dir: \"{}\"\n}}\n",
            dir.join("jetstream").display()
        );
        fs.write_atomic(&conf, text.as_bytes(), Perms::Exact(os::Mode::PRIVATE_FILE))
            .expect("the server's config");
        let mut child = Command::new(program())
            .arg("-c")
            .arg(&conf)
            .args(["-l", "/dev/stdout"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("nats-server starts");
        let mut log = BufReader::new(child.stdout.take().expect("a log pipe"));
        let mut line = String::new();
        let mut address = None;
        loop {
            line.clear();
            let read = log.read_line(&mut line).expect("the server's log");
            assert!(read > 0, "the server ended before it was ready");
            if let Some((_, said)) = line.split_once(LISTENING) {
                address = Some(said.trim().to_owned());
            }
            if line.contains("Server is ready") {
                break;
            }
        }
        let address = address.expect("the address in the server's log");
        NatsServer {
            child,
            _log: log,
            url: format!("nats://{address}"),
            dir: dir.to_path_buf(),
        }
    }

    /// A client of the server, connected with its token.
    pub async fn client(&self) -> async_nats::Client {
        async_nats::ConnectOptions::with_token(TOKEN.to_owned())
            .connect(&self.url)
            .await
            .expect("a client of the test's server")
    }

    /// The server ended with a kill and started again on the same address.
    #[must_use]
    pub fn restart(self) -> NatsServer {
        let port = self.url.rsplit(':').next().expect("a port").to_owned();
        let dir = self.dir.clone();
        drop(self);
        Self::start_on(&dir, &port)
    }
}

impl Drop for NatsServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
