//! The program under a test home: with the `test-support` feature and the home named in the environment, it runs on the clock
//! that every process of the home shares and reaches named moments that a scenario holds. Without the feature none of this is
//! in the program (`tests/daemon.rs` proves it on the built program), so this file is the feature's.
#![cfg(feature = "test-support")]
#![allow(
    clippy::disallowed_methods,
    reason = "a test of processes: it looks at the files of its own test home"
)]

use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use file_system::{Fs, Open};
use test_dir::TestDir;
use worker_test_support::{SharedClock, TestMoments, TEST_HOME_VARIABLE};

const PROGRAM: &str = env!("CARGO_BIN_EXE_ctxloom-next");

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

/// A home with a test home beside its data directory; whatever started in it is ended when this drops.
struct World {
    dir: TestDir,
}

impl World {
    fn new(name: &str) -> World {
        World {
            dir: TestDir::new(name),
        }
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    fn test_home(&self) -> PathBuf {
        self.dir.path().join("test-home")
    }

    /// A supervisor of this home, its output in `log`.
    fn supervisor(&self, log: &str) -> Child {
        let out = fs()
            .open(&self.dir.path().join(log), Open::Append(os::Mode::FILE))
            .unwrap();
        self.command(&[
            "supervise",
            "--first-wait-ms",
            "50",
            "--longest-wait-ms",
            "3600000",
        ])
        .stdout(Stdio::null())
        .stderr(out)
        .spawn()
        .unwrap()
    }

    fn log(&self, name: &str) -> String {
        fs().read_to_string(&self.dir.path().join(name))
            .unwrap_or_default()
    }

    fn record(&self, name: &str) -> Option<(u32, String)> {
        let text = fs()
            .read_to_string(&self.data().join("supervisor").join(format!("{name}.proc")))
            .ok()?;
        let mut lines = text.lines();
        Some((lines.next()?.parse().ok()?, lines.next()?.to_string()))
    }

    /// The daemon has written the record that it serves by.
    fn serves(&self) -> bool {
        self.data().join("daemon").join("daemon.door").exists()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(PROGRAM);
        command
            .args(args)
            .arg("--data")
            .arg(self.data())
            .env(TEST_HOME_VARIABLE, self.test_home())
            .env_remove("CTXLOOM_DATA_DIR")
            .env_remove("CTXLOOM_NEXT_DATA_DIR")
            .stdin(Stdio::null());
        command
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = self.command(&["daemon", "stop"]).output();
        for name in ["daemon", "supervisor"] {
            let record = self.data().join("supervisor").join(format!("{name}.proc"));
            if let Some(pid) = fs()
                .read_to_string(&record)
                .ok()
                .and_then(|t| t.lines().next().and_then(|l| l.parse::<i32>().ok()))
            {
                // SAFETY: kill takes two integers and touches no memory of ours; a number that is gone is ESRCH.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
        }
    }
}

/// The supervisor runs on the machine's time, not on the clock of the test home (which starts on 2027-01-01 and stands still): a
/// program that ended is started again whatever a scenario's clock says, and no sleeper of it waits on that clock.
#[test]
fn the_supervisor_waits_by_the_machines_time_and_not_the_clock_of_the_test_home() {
    let world = World::new("test-home-clock");
    // The daemon is killed at the moment it is bound, each time it is started: a program that ends at once.
    TestMoments::open(&world.test_home())
        .unwrap()
        .kill("daemon-starting")
        .unwrap();
    let clock = SharedClock::open(&world.test_home()).unwrap();
    let log = world.dir.path().join("supervisor.out");
    let out = fs().open(&log, Open::Append(os::Mode::FILE)).unwrap();
    let mut supervisor = world
        .command(&["supervise", "--first-wait-ms", "100"])
        .stdout(Stdio::null())
        .stderr(out)
        .spawn()
        .unwrap();
    // The daemon ended at once and is started again after the machine's wait. The log is looked at until it says so: a wait for an effect.
    let backstop = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let said = loop {
        let said = fs().read_to_string(&log).unwrap_or_default();
        if said.contains("daemon: ended, started again at") || std::time::Instant::now() > backstop
        {
            break said;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    // 2027-01-01T00:00:00Z is 1798761600: the time of the test home's clock is not the time that was waited for.
    assert!(said.contains("daemon: ended, started again at"), "{said}");
    assert!(!said.contains("started again at 17987616"), "{said}");
    // The daemon's own wait for a runner (30 seconds) is on that clock; a wait of the supervisor (a tenth of a second) would be due at once.
    assert!(
        clock
            .next_due()
            .is_none_or(|due| due.since_epoch() >= Duration::from_secs(1_798_761_601)),
        "the supervisor waits on the test home's clock: {:?}",
        clock.next_due()
    );
    supervisor.kill().unwrap();
    supervisor.wait().unwrap();
}

/// A scenario that holds the daemon at the moment it is bound keeps it from serving: the command that started it waits, the
/// status says it does not serve, and once the moment is let go the command returns with the daemon serving.
#[test]
fn a_daemon_held_at_a_moment_does_not_serve_until_it_is_let_go() {
    let world = World::new("test-home-moment");
    let moments = TestMoments::open(&world.test_home()).unwrap();
    moments.hold("daemon-starting").unwrap();
    let start = world
        .command(&["daemon", "start", "--wait-s", "120"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    moments.wait_held("daemon-starting", 1).unwrap();
    let status = world.command(&["daemon", "status"]).output().unwrap();
    let said = String::from_utf8_lossy(&status.stdout);
    assert!(said.contains("daemon: not serving"), "{said}");
    assert_eq!(moments.release("daemon-starting").unwrap(), 1);
    let done = start.wait_with_output().unwrap();
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    let said = String::from_utf8_lossy(&done.stdout);
    assert!(said.contains("the daemon serves at https://"), "{said}");
}

/// Waits until `what` holds: a program is started or ended, which no test forces; the wait is bounded and says what it was for.
fn until(what: &str, mut holds: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !holds() {
        assert!(Instant::now() < deadline, "gave up waiting until {what}");
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn alive(pid: u32, started: &str) -> bool {
    fs().read_to_string(Path::new(&format!("/proc/{pid}/stat")))
        .ok()
        .and_then(|stat| {
            let mut fields = stat[stat.rfind(')')? + 1..].split_whitespace();
            // A zombie (state Z) has ended and awaits its parent's reap: the entry is there and nothing runs.
            (fields.next()? != "Z").then(|| fields.nth(18).map(str::to_string))?
        })
        .is_some_and(|now| now == started)
}

/// A process that has ended and has not been reaped yet (its new parent is slow, as under load) is a zombie: its `/proc` entry stays
/// with the same start time, and it runs nothing. The stop says "ended" when the daemon's lock is free, which is at its exit, before
/// its parent reaps it, so what "alive" asks must not count a zombie.
#[test]
fn a_process_that_ended_and_is_not_reaped_is_not_alive() {
    let mut child = Command::new("/bin/sleep").arg("60").spawn().unwrap();
    let pid = child.id();
    let started = fs()
        .read_to_string(Path::new(&format!("/proc/{pid}/stat")))
        .map(|stat| {
            stat[stat.rfind(')').unwrap() + 1..]
                .split_whitespace()
                .nth(19)
                .unwrap()
                .to_string()
        })
        .unwrap();
    assert!(alive(pid, &started));
    // SAFETY: kill takes two integers and touches no memory of ours.
    unsafe { libc::kill(i32::try_from(pid).unwrap(), libc::SIGKILL) };
    // Not waited for: it stays a zombie until `wait`. The exit is awaited by its process descriptor, not by a reap.
    let mut info = std::mem::MaybeUninit::<libc::siginfo_t>::zeroed();
    // SAFETY: waitid with WNOWAIT leaves the child unreaped; `info` is ours and large enough.
    let seen = unsafe {
        libc::waitid(
            libc::P_PID,
            pid,
            info.as_mut_ptr(),
            libc::WEXITED | libc::WNOWAIT,
        )
    };
    assert_eq!(seen, 0);
    assert!(!alive(pid, &started), "a zombie runs nothing");
    child.wait().unwrap();
}

/// A stop that arrives once the supervisor's record stands, before it has done anything else, is a stop: the supervisor ends
/// by itself, well, and nothing is left. (A signal that came before its handler stood would end the supervisor by the
/// signal's own default action: no stop, no word, and the lock freed as if it had.)
#[test]
fn a_stop_that_comes_as_soon_as_the_record_stands_is_a_stop() {
    let world = World::new("test-home-stop-early");
    let moments = TestMoments::open(&world.test_home()).unwrap();
    moments.hold("supervisor-recorded").unwrap();
    let mut supervisor = world.supervisor("a.log");
    moments.wait_held("supervisor-recorded", 1).unwrap();
    // What `daemon stop` does, in its order: the mark, then the signal to the supervisor its record names.
    let (pid, _) = world.record("supervisor").unwrap();
    fs().write_atomic(
        &world.data().join("supervisor").join("stop"),
        b"stop\n",
        file_system::Perms::Exact(os::Mode::PRIVATE_FILE),
    )
    .unwrap();
    // SAFETY: kill takes two integers and touches no memory of ours.
    unsafe { libc::kill(i32::try_from(pid).unwrap(), libc::SIGTERM) };
    moments.release("supervisor-recorded").unwrap();
    let status = supervisor.wait().unwrap();
    assert_eq!(
        status.signal(),
        None,
        "ended by a signal: {}",
        world.log("a.log")
    );
    assert!(status.success(), "{}", world.log("a.log"));
    assert!(
        world.log("a.log").contains("stopping"),
        "{}",
        world.log("a.log")
    );
}

/// A supervisor killed at any step of starting a program leaves either nothing that holds the program's lock, or the
/// program with a record the next supervisor takes it over by: never a program that holds its lock and that nobody finds.
#[test]
fn a_supervisor_killed_at_any_step_of_a_start_leaves_no_program_nobody_finds() {
    for step in [
        "kept-locked",
        "kept-spawned",
        "kept-identified",
        "kept-recorded",
    ] {
        let world = World::new("test-home-kept-killed");
        TestMoments::open(&world.test_home())
            .unwrap()
            .kill(step)
            .unwrap();
        let mut first = world.supervisor("a.log");
        assert_eq!(
            first.wait().unwrap().signal(),
            Some(libc::SIGKILL),
            "{step}"
        );
        let lock = world.data().join("supervisor").join("daemon.lock");
        let free = file_lock::lock_within(fs().as_ref(), &lock, Duration::from_secs(5));
        let held = free.is_err();
        drop(free);
        let record = world
            .record("daemon")
            .filter(|(pid, started)| alive(*pid, started));
        assert!(
            !held || record.is_some(),
            "{step}: the daemon holds its lock and its record names no living process"
        );
        let mut second = world.supervisor("b.log");
        until(&format!("{step}: the daemon is kept again"), || {
            let said = world.log("b.log");
            said.contains("daemon: started") || said.contains("daemon: found running, taken over")
        });
        let now = world.record("daemon").unwrap();
        assert!(alive(now.0, &now.1), "{step}");
        let said = world.log("b.log");
        // Let go before the kill: the program runs and its record stands, so it is taken over and not started again.
        assert_eq!(
            said.contains("daemon: found running, taken over"),
            step == "kept-released",
            "{step}: {said}"
        );
        assert!(
            !said.contains("daemon: cannot be started"),
            "{step}: {said}"
        );
        second.kill().unwrap();
        second.wait().unwrap();
    }
}

/// A stop that finds the supervisor gone (killed) and its programs running ends them: "ended" is said of the home. With
/// nothing left it says nothing runs.
#[test]
fn a_stop_after_a_killed_supervisor_ends_what_it_left() {
    let world = World::new("test-home-stop-left");
    let mut supervisor = world.supervisor("a.log");
    until("the daemon runs", || {
        world.record("daemon").is_some_and(|(p, s)| alive(p, &s))
    });
    // The daemon is asked how many agents run only once it serves: a daemon that runs is not yet one that serves.
    until("the daemon serves", || world.serves());
    let daemon = world.record("daemon").unwrap();
    supervisor.kill().unwrap();
    supervisor.wait().unwrap();
    assert!(alive(daemon.0, &daemon.1), "it outlives the supervisor");
    let stopped = world.command(&["daemon", "stop"]).output().unwrap();
    // The daemon that serves is asked and knows that no agent runs.
    let said = String::from_utf8_lossy(&stopped.stdout).into_owned();
    assert!(said.contains("no agents run"), "{said}");
    assert!(said.ends_with("the daemon has ended\n"), "{said}");
    assert!(!alive(daemon.0, &daemon.1), "nothing of the home runs");
    let again = world.command(&["daemon", "stop"]).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&again.stdout),
        "no daemon is running\n"
    );
}

/// A stop that comes while a supervisor holds its lock and has not yet written its record is refused with a word, and does
/// nothing to it: it is neither a supervisor to stop nor nothing.
#[test]
fn a_stop_while_a_supervisor_is_starting_is_refused_and_leaves_it_be() {
    let world = World::new("test-home-stop-starting");
    let moments = TestMoments::open(&world.test_home()).unwrap();
    moments.hold("supervisor-locked").unwrap();
    let mut supervisor = world.supervisor("a.log");
    moments.wait_held("supervisor-locked", 1).unwrap();
    let stopped = world
        .command(&["daemon", "stop", "--ask-wait-s", "1"])
        .output()
        .unwrap();
    assert!(!stopped.status.success());
    assert!(
        String::from_utf8_lossy(&stopped.stderr).contains("starting"),
        "{}",
        String::from_utf8_lossy(&stopped.stderr)
    );
    moments.release("supervisor-locked").unwrap();
    until("the supervisor runs", || {
        world.record("supervisor").is_some()
    });
    assert!(supervisor.try_wait().unwrap().is_none());
    supervisor.kill().unwrap();
    supervisor.wait().unwrap();
}

/// A supervisor of the home whose daemon is held before it serves: the state "runs, and does not serve yet", forced by a moment and not
/// by timing. The daemon is let go by [`Held::release`], or when this drops.
struct Held<'a> {
    world: &'a World,
    moments: TestMoments,
    supervisor: Child,
}

impl<'a> Held<'a> {
    fn new(world: &'a World) -> Held<'a> {
        let moments = TestMoments::open(&world.test_home()).unwrap();
        moments.hold("daemon-starting").unwrap();
        let supervisor = world.supervisor("held.log");
        moments.wait_held("daemon-starting", 1).unwrap();
        assert!(!world.serves(), "the daemon is held before it serves");
        Held {
            world,
            moments,
            supervisor,
        }
    }

    fn release(&self) {
        self.moments.release("daemon-starting").unwrap();
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.release();
        let _ = self.world.command(&["daemon", "stop"]).output();
        let _ = self.supervisor.kill();
        let _ = self.supervisor.wait();
    }
}

/// A plain stop of a daemon that runs and does not serve in time ends it all the same, and says that it could not ask.
#[test]
fn a_plain_stop_of_a_daemon_that_does_not_serve_says_it_could_not_ask_and_ends_it() {
    let world = World::new("test-home-stop-silent");
    let held = Held::new(&world);
    let stopped = world
        .command(&["daemon", "stop", "--ask-wait-s", "1"])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&stopped.stdout);
    assert!(stopped.status.success(), "{said}");
    assert!(
        said.contains("could not be asked how many agents run"),
        "{said}"
    );
    assert!(said.ends_with("the daemon has ended\n"), "{said}");
    drop(held);
}

/// A stop that is to end the agents too does not stop a daemon that cannot be asked: refused, nothing is stopped, and it says what to do.
#[test]
fn a_stop_with_agents_of_a_daemon_that_does_not_serve_is_refused_and_stops_nothing() {
    let world = World::new("test-home-stop-silent-agents");
    let held = Held::new(&world);
    let stopped = world
        .command(&["daemon", "stop", "--with-agents", "--ask-wait-s", "1"])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&stopped.stderr);
    assert!(!stopped.status.success());
    assert!(said.contains("agents-not-stopped"), "{said}");
    assert!(said.contains("nothing was stopped"), "{said}");
    let daemon = world.record("daemon").unwrap();
    assert!(alive(daemon.0, &daemon.1), "the daemon was not touched");
    drop(held);
}

/// A daemon that is on its way is waited for, and then asked: the stop says what it was told, or that it could not be told.
#[test]
fn a_stop_waits_for_a_daemon_that_is_on_its_way_and_then_asks_it() {
    let world = World::new("test-home-stop-waits");
    let held = Held::new(&world);
    let stopping = world
        .command(&["daemon", "stop"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // The stop is in its wait: the daemon is let go only now, so it serves after the stop began to wait.
    std::thread::sleep(Duration::from_millis(300));
    held.release();
    let out = stopping.wait_with_output().unwrap();
    // Asked once it serves, the daemon knows that no agent runs.
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        said.contains("no agents run") && said.ends_with("the daemon has ended\n"),
        "{said}"
    );
    drop(held);
}

/// With no daemon and no supervisor, a stop that is to end the agents does not look like success: agents outlive a daemon.
#[test]
fn a_stop_with_agents_with_no_daemon_fails_and_says_what_to_do() {
    let world = World::new("test-home-stop-none-agents");
    let stopped = world
        .command(&["daemon", "stop", "--with-agents"])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&stopped.stderr);
    assert!(!stopped.status.success());
    assert!(said.contains("no-daemon-to-end-agents"), "{said}");
    assert!(said.contains("daemon start"), "{said}");
    let plain = world.command(&["daemon", "stop"]).output().unwrap();
    assert!(plain.status.success());
    assert_eq!(
        String::from_utf8_lossy(&plain.stdout),
        "no daemon is running\n"
    );
}
