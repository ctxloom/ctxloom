//! The supervisor, its two programs and the stop, as real processes: the program under test is this crate's own binary, the
//! bus is a small program of the test's own (and the real nats-server where the claim is about it), on a data directory of
//! the test's own. Every process a test starts is ended by the test, also when it fails.
//!
//! The waits are made short with the supervisor's own settings; what the waits are is the `supervisor` crate's tests'.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use file_system::{Fs, Open};
use test_dir::TestDir;
use tonic_health::pb::health_client::HealthClient;
use tonic_health::pb::HealthCheckRequest;

const PROGRAM: &str = env!("CARGO_BIN_EXE_ctxloom-next");
const FIRST_WAIT_MS: &str = "50";
const AN_HOUR_MS: &str = "3600000";

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

/// A program that says it is a nats-server of `version`, and does nothing for an hour: not the pinned file, whatever it says.
fn fake_nats(dir: &Path, version: &str) -> PathBuf {
    let body = format!("if [ \"$1\" = \"--version\" ]; then echo 'nats-server: {version}'; exit 0; fi\nexec sleep 3600\n");
    fixture_program::install_program(fs().as_ref(), &dir.join("nats-server"), &body).unwrap()
}

/// The nats-server the claims about NATS are made of: the pinned one, fetched by `just nats-server`.
fn real_nats() -> PathBuf {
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct Who {
    pid: u32,
    started: String,
}

fn started_of(pid: u32) -> Option<String> {
    let stat = fs()
        .read_to_string(Path::new(&format!("/proc/{pid}/stat")))
        .ok()?;
    stat[stat.rfind(')')? + 1..]
        .split_whitespace()
        .nth(19)
        .map(str::to_string)
}

fn alive(who: &Who) -> bool {
    started_of(who.pid).is_some_and(|s| s == who.started)
}

fn kill(who: &Who, signal: i32) {
    if alive(who) {
        // SAFETY: kill takes two integers and touches no memory of ours.
        unsafe { libc::kill(i32::try_from(who.pid).unwrap(), signal) };
    }
}

/// A home: a data directory, its supervisors and what they started, all ended when this drops.
struct Home {
    dir: TestDir,
    children: Vec<Child>,
}

impl Home {
    fn new() -> Home {
        Home {
            dir: TestDir::new("supervision"),
            children: vec![],
        }
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    fn supervisor(&self, nats: &Path, log: &str, wait_ms: &str) -> Command {
        let mut command = Command::new(PROGRAM);
        let out = fs()
            .open(&self.dir.path().join(log), Open::Append(os::Mode::FILE))
            .unwrap();
        command
            .args(["supervise", "--data"])
            .arg(self.data())
            .arg("--nats-server")
            .arg(nats)
            .args(["--first-wait-ms", wait_ms, "--longest-wait-ms", "3600000"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(out);
        command
    }

    fn start_supervisor(&mut self, nats: &Path, log: &str) -> usize {
        let child = self.supervisor(nats, log, FIRST_WAIT_MS).spawn().unwrap();
        self.children.push(child);
        self.children.len() - 1
    }

    fn log(&self, name: &str) -> String {
        fs().read_to_string(&self.dir.path().join(name))
            .unwrap_or_default()
    }

    fn record(&self, name: &str) -> Option<Who> {
        let text = fs()
            .read_to_string(&self.data().join("supervisor").join(format!("{name}.proc")))
            .ok()?;
        let mut lines = text.lines();
        Some(Who {
            pid: lines.next()?.parse().ok()?,
            started: lines.next()?.to_string(),
        })
    }

    fn stop(&self) -> std::process::Output {
        Command::new(PROGRAM)
            .args(["daemon", "stop", "--data"])
            .arg(self.data())
            .output()
            .unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        for child in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
        for name in ["daemon", "bus"] {
            if let Some(who) = self.record(name) {
                kill(&who, libc::SIGKILL);
            }
        }
    }
}

/// Waits until `what` holds: a program is started or ended, which no test forces; the wait is bounded and says what it was for.
fn until(what: &str, mut holds: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !holds() {
        assert!(Instant::now() < deadline, "gave up waiting until {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Whether the health check of the daemon of `home` says it serves: dialed as every client of the daemon does, at the
/// address of its record, trusting the certificate in it.
fn serves(home: &Home) -> bool {
    let Ok(bytes) = fs().read(&home.data().join("daemon").join("daemon.door")) else {
        return false;
    };
    let Some(record) = local_record::Record::<()>::decode(&bytes) else {
        return false;
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let Ok(channel) = local_dial::pinned_channel(
            &record.endpoint.url(),
            &record.cert,
            Duration::from_secs(1),
            local_record::Keepalive::default(),
        )
        .await
        else {
            return false;
        };
        HealthClient::new(channel)
            .check(HealthCheckRequest {
                service: String::new(),
            })
            .await
            .is_ok_and(|answer| answer.into_inner().status == 1)
    })
}

/// A daemon that serves, as the record names it.
fn daemon_serves(home: &Home) -> Option<Who> {
    let who = home.record("daemon").filter(alive)?;
    serves(home).then_some(who)
}

/// A daemon that was killed is followed by another, though no command was run in between.
#[test]
fn a_daemon_that_was_killed_is_followed_by_another() {
    let mut home = Home::new();
    let nats = real_nats();
    home.start_supervisor(&nats, "a.log");
    until("a daemon serves", || daemon_serves(&home).is_some());
    let first = home.record("daemon").unwrap();
    kill(&first, libc::SIGKILL);
    until("another daemon serves", || {
        daemon_serves(&home).is_some_and(|who| who != first)
    });
}

/// A supervisor that is killed leaves both programs running; the next one finds them and takes them over, and then keeps them.
#[test]
fn a_killed_supervisor_leaves_both_and_the_next_one_takes_over() {
    let mut home = Home::new();
    let nats = real_nats();
    let first = home.start_supervisor(&nats, "a.log");
    until("a daemon serves", || daemon_serves(&home).is_some());
    let (daemon, bus) = (home.record("daemon").unwrap(), home.record("bus").unwrap());
    home.children[first].kill().unwrap();
    home.children[first].wait().unwrap();
    assert!(alive(&daemon) && alive(&bus), "both outlive the supervisor");

    home.start_supervisor(&nats, "b.log");
    until("the next one has taken both over", || {
        let said = home.log("b.log");
        said.contains("bus: found running, taken over")
            && said.contains("daemon: found running, taken over")
    });
    assert_eq!(
        (home.record("daemon"), home.record("bus")),
        (Some(daemon.clone()), Some(bus))
    );
    assert!(
        !home.log("b.log").contains("started\n"),
        "nothing was started over them"
    );
    kill(&daemon, libc::SIGKILL);
    until("the taken-over daemon is followed by another", || {
        daemon_serves(&home).is_some_and(|who| who != daemon)
    });
}

/// Two supervisors of one home at once: one wins, the other ends at once and starts nothing.
#[test]
fn of_two_supervisors_at_once_one_wins() {
    let mut home = Home::new();
    let nats = real_nats();
    let a = home.start_supervisor(&nats, "a.log");
    let b = home.start_supervisor(&nats, "b.log");
    let ended = |home: &mut Home, i: usize| home.children[i].try_wait().unwrap().is_some();
    until("one of them has ended", || {
        ended(&mut home, a) || ended(&mut home, b)
    });
    until("a daemon serves", || daemon_serves(&home).is_some());
    assert!(
        ended(&mut home, a) != ended(&mut home, b),
        "exactly one is left"
    );
    let loser = if ended(&mut home, a) {
        "a.log"
    } else {
        "b.log"
    };
    assert!(home
        .log(loser)
        .contains("another supervisor keeps this home"));
    assert!(!home.log(loser).contains("started"));
}

/// A stop ends the supervisor and the two programs it kept, and nothing comes back.
#[test]
fn a_stop_ends_the_supervisor_the_daemon_and_the_bus() {
    let mut home = Home::new();
    let nats = real_nats();
    let sup = home.start_supervisor(&nats, "a.log");
    until("a daemon serves", || daemon_serves(&home).is_some());
    let (daemon, bus) = (home.record("daemon").unwrap(), home.record("bus").unwrap());
    let out = home.stop();
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("the daemon has ended"));
    assert!(!alive(&daemon) && !alive(&bus));
    // The stop answers once the supervisor's lock is free; its process is over a moment after it let go of it.
    until("the supervisor has ended", || {
        home.children[sup].try_wait().unwrap().is_some()
    });
    assert!(
        !home.log("a.log").contains("ended, started again"),
        "{}",
        home.log("a.log")
    );
}

/// A stop while the daemon waits to be started again after a crash: it is not started again.
#[test]
fn a_stop_during_a_wait_after_a_crash_brings_nothing_back() {
    let mut home = Home::new();
    let nats = real_nats();
    // A wait of an hour: the daemon that dies stays down until the stop comes.
    let child = home.supervisor(&nats, "a.log", AN_HOUR_MS).spawn().unwrap();
    home.children.push(child);
    until("a daemon serves", || daemon_serves(&home).is_some());
    let daemon = home.record("daemon").unwrap();
    kill(&daemon, libc::SIGKILL);
    until("the supervisor has seen it end", || {
        home.log("a.log").contains("daemon: ended")
    });
    let out = home.stop();
    assert!(out.status.success(), "{out:?}");
    until("the supervisor has ended", || {
        home.children[0].try_wait().unwrap().is_some()
    });
    assert!(
        home.record("daemon")
            .is_some_and(|who| who == daemon && !alive(&who)),
        "no new daemon"
    );
}

/// A stop when nothing keeps the home says so and succeeds.
#[test]
fn a_stop_with_nothing_running_says_so() {
    let home = Home::new();
    let out = home.stop();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("no daemon is running"));
}

/// A missing nats-server is named, with what to do; the daemon serves meanwhile, and the bus comes up once the program is there.
#[test]
fn a_missing_nats_server_is_named_and_the_daemon_goes_on() {
    let mut home = Home::new();
    let nats = home.dir.path().join("nats-server");
    home.start_supervisor(&nats, "a.log");
    until("the daemon serves", || daemon_serves(&home).is_some());
    until("the bus is named as not startable", || {
        home.log("a.log").contains("bus: cannot be started")
    });
    let said = home.log("a.log");
    assert!(
        said.contains(&nats.display().to_string()) && said.contains("install ctxloom again"),
        "{said}"
    );
    // The pinned program, put where it was missing.
    let bytes = fs().read(&real_nats()).unwrap();
    fs().write_atomic(
        &nats,
        &bytes,
        file_system::Perms::Exact(os::Mode::from_bits(0o755)),
    )
    .unwrap();
    until("the bus starts", || {
        home.log("a.log").contains("bus: started")
    });
}

/// With the real nats-server: the bus is always there, with a key made at the first start (0600, in no command line), and
/// the daemon says "serving, protocol 1" on it; a killed bus comes back where it was, and the daemon is still there.
#[test]
fn the_real_bus_is_kept_and_the_daemon_says_it_serves_on_it() {
    use worker_bus::{client_options, KeyFile, Keys};
    let mut home = Home::new();
    home.start_supervisor(&real_nats(), "a.log");
    until("a daemon serves", || daemon_serves(&home).is_some());
    let key_path = home.data().join("bus").join("key");
    let endpoint_path = home.data().join("bus").join("endpoint");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    // The address is read at each try: a start whose port was taken by a stranger between its choosing and its binding ends at once, and
    // the supervisor starts it again on another port. The daemon serving does not say that the bus is up, so nothing is read of the bus
    // before it answers: the record of a process that ended at its start is no bus.
    let hello = || {
        let key = KeyFile::new(fs(), &key_path).shared().ok()?;
        let url = fs().read_to_string(&endpoint_path).ok()?;
        runtime.block_on(async {
            let client = client_options(&key).connect(url.trim()).await.ok()?;
            let reply = tokio::time::timeout(
                Duration::from_secs(2),
                client.request("ctxloom.daemon.hello", "".into()),
            )
            .await
            .ok()?
            .ok()?;
            Some(String::from_utf8_lossy(&reply.payload).into_owned())
        })
    };
    until("the daemon says it serves on the bus", || {
        hello().as_deref() == Some("serving, protocol 1")
    });
    let key = KeyFile::new(fs(), &key_path).shared().unwrap();
    let mode = fs().metadata(&key_path).unwrap().mode.unwrap().bits() & 0o777;
    assert_eq!(mode, 0o600);
    let bus = home.record("bus").unwrap();
    let cmdline = fs()
        .read_to_string(Path::new(&format!("/proc/{}/cmdline", bus.pid)))
        .unwrap();
    assert!(
        !cmdline.contains(&*key.to_text()),
        "the key is in no command line"
    );
    let url = fs().read_to_string(&endpoint_path).unwrap();

    kill(&bus, libc::SIGKILL);
    until("the bus is back", || {
        home.record("bus")
            .is_some_and(|who| who != bus && alive(&who))
    });
    // Where it was, if that port was still free when it was started again: a stranger can take the port of a bus that is away, and it
    // is then started on another (the next test).
    let now = fs().read_to_string(&endpoint_path).unwrap();
    if now != url {
        let port: u16 = url.trim().rsplit(':').next().unwrap().parse().unwrap();
        assert!(
            std::net::TcpListener::bind(("127.0.0.1", port)).is_err(),
            "the bus moved though its port was free: {url} -> {now}"
        );
    }
    until("the daemon still says it serves", || {
        hello().as_deref() == Some("serving, protocol 1")
    });
}

/// A bus whose port another process has taken while it was away is started again on another port, and the daemon follows it: it ends,
/// the supervisor starts it again, and it says it serves on the address that is recorded now. The stranger holds the port from before
/// the bus is started again, so that no race is waited for.
#[test]
fn the_daemon_follows_a_bus_that_comes_back_on_another_port() {
    use worker_bus::{client_options, KeyFile, Keys};
    let mut home = Home::new();
    // The bus is started again after a wait that leaves the test time to take its port.
    let child = home
        .supervisor(&real_nats(), "a.log", "1500")
        .spawn()
        .unwrap();
    home.children.push(child);
    until("a daemon serves", || daemon_serves(&home).is_some());
    let key = KeyFile::new(fs(), &home.data().join("bus").join("key"))
        .shared()
        .unwrap();
    let endpoint = || {
        fs().read_to_string(&home.data().join("bus").join("endpoint"))
            .unwrap()
            .trim()
            .to_string()
    };
    let before = endpoint();
    let port: u16 = before.rsplit(':').next().unwrap().parse().unwrap();
    let bus = home.record("bus").unwrap();
    kill(&bus, libc::SIGKILL);
    until("the bus has ended", || !alive(&bus));
    let _stranger = std::net::TcpListener::bind(("127.0.0.1", port)).expect("the port is free");
    until("the bus is back on another port", || {
        home.record("bus")
            .is_some_and(|who| who != bus && alive(&who))
            && endpoint() != before
    });
    let after = endpoint();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    until("the daemon says it serves on the new address", || {
        runtime.block_on(async {
            let Ok(Ok(client)) =
                tokio::time::timeout(Duration::from_secs(2), client_options(&key).connect(&after))
                    .await
            else {
                return false;
            };
            tokio::time::timeout(
                Duration::from_secs(2),
                client.request("ctxloom.daemon.hello", "".into()),
            )
            .await
            .ok()
            .and_then(Result::ok)
            .is_some_and(|reply| reply.payload.as_ref() == b"serving, protocol 1")
        })
    });
}

/// A nats-server that is not the pinned one is not started, and the supervisor says why, with what to do: one that is not
/// there, one of another version, and one of the pinned version that is not the pinned file.
#[test]
fn a_nats_server_that_is_missing_other_or_altered_is_named_with_what_to_do() {
    let pinned = worker_bus::Expected::pinned().version;
    for (kind, version, words) in [
        ("missing", None, "nats-server is not at"),
        ("other", Some("v1.0.0".to_string()), "says v1.0.0"),
        (
            "altered",
            Some(pinned),
            "is not the file that ctxloom ships",
        ),
    ] {
        let mut home = Home::new();
        let dir = home.dir.path().join(kind);
        let nats = match version {
            Some(version) => {
                fs().create_dir_all(&dir, os::Mode::from_bits(0o755))
                    .unwrap();
                fake_nats(&dir, &version)
            }
            None => dir.join("nats-server"),
        };
        home.start_supervisor(&nats, "a.log");
        until(words, || home.log("a.log").contains(words));
        let said = home.log("a.log");
        assert!(said.contains("bus: cannot be started"), "{kind}: {said}");
        assert!(said.contains("install ctxloom again"), "{kind}: {said}");
    }
}
