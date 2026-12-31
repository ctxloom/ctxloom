//! The supervisor, the daemon it keeps and the stop, as real processes: the program under test is this crate's own binary, on a
//! data directory of the test's own. Every process a test starts is ended by the test, also when it fails.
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

    fn supervisor(&self, log: &str, wait_ms: &str) -> Command {
        let mut command = Command::new(PROGRAM);
        let out = fs()
            .open(&self.dir.path().join(log), Open::Append(os::Mode::FILE))
            .unwrap();
        command
            .args(["supervise", "--data"])
            .arg(self.data())
            .args(["--first-wait-ms", wait_ms, "--longest-wait-ms", "3600000"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(out);
        command
    }

    fn start_supervisor(&mut self, log: &str) -> usize {
        let child = self.supervisor(log, FIRST_WAIT_MS).spawn().unwrap();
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
        if let Some(who) = self.record("daemon") {
            kill(&who, libc::SIGKILL);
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
    home.start_supervisor("a.log");
    until("a daemon serves", || daemon_serves(&home).is_some());
    let first = home.record("daemon").unwrap();
    kill(&first, libc::SIGKILL);
    until("another daemon serves", || {
        daemon_serves(&home).is_some_and(|who| who != first)
    });
}

/// A supervisor that is killed leaves the daemon running; the next one finds it and takes it over, and then keeps it.
#[test]
fn a_killed_supervisor_leaves_the_daemon_and_the_next_one_takes_over() {
    let mut home = Home::new();
    let first = home.start_supervisor("a.log");
    until("a daemon serves", || daemon_serves(&home).is_some());
    let daemon = home.record("daemon").unwrap();
    home.children[first].kill().unwrap();
    home.children[first].wait().unwrap();
    assert!(alive(&daemon), "it outlives the supervisor");

    home.start_supervisor("b.log");
    until("the next one has taken it over", || {
        home.log("b.log")
            .contains("daemon: found running, taken over")
    });
    assert_eq!(home.record("daemon"), Some(daemon.clone()));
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
    let a = home.start_supervisor("a.log");
    let b = home.start_supervisor("b.log");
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

/// A stop ends the supervisor and the daemon it kept, and nothing comes back.
#[test]
fn a_stop_ends_the_supervisor_and_the_daemon() {
    let mut home = Home::new();
    let sup = home.start_supervisor("a.log");
    until("a daemon serves", || daemon_serves(&home).is_some());
    let daemon = home.record("daemon").unwrap();
    let out = home.stop();
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("the daemon has ended"));
    assert!(!alive(&daemon));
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
    // A wait of an hour: the daemon that dies stays down until the stop comes.
    let child = home.supervisor("a.log", AN_HOUR_MS).spawn().unwrap();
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
