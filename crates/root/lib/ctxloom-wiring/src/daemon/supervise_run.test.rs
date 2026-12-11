//! The supervisor over real processes: a fake server script, started for
//! real, that ends as a plan says; the clock is the test's own and stands
//! still, so no backoff is waited out. What the machine does (a signal
//! killing a process, an exit status) is real.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use ctxloom_compose::daemon::files::DaemonFiles;
use ctxloom_compose::fixtures;

use super::super::supervise::{Ended, Misread, Phase, Seen};
use super::{hear_stop, supervise, Start, Time, Unsupervised};
use ctxloom_compose::daemon::Health;

/// The stamp the supervised build has, and the wall clock's reading.
const STAMP: &str = "v0.7.0-abc1234-20261207T101500";
const WALL: i64 = 1_796_638_500;

/// A world: a home, its daemon files, and a fake server script whose Nth
/// start does what line N of its plan says.
struct World {
    _root: file_system::Rooted,
    dir: std::path::PathBuf,
    server: std::path::PathBuf,
    files: DaemonFiles,
    /// The home config's misreading, while it does not read.
    misread: std::cell::RefCell<Option<Misread>>,
    /// Whether the servers are seen serving (a real one is seen through its
    /// discovery file and a health call, which the fake script has not).
    serving: std::cell::Cell<bool>,
}

const SCRIPT: &str = r#"#!/bin/sh
d=$1
echo $$ > "$d/pid"
n=$(cat "$d/count" 2>/dev/null || echo 0)
n=$((n+1))
echo "$n" > "$d/count"
cat "$d/home/.ctxloom/daemon/supervisor.pid" > "$d/saw" 2>/dev/null
mode=$(sed -n "${n}p" "$d/plan")
# An end waits for the supervisor's first look at this process, which marks
# `looked.<pid>`: a server that ends before it was ever looked at is a server
# that never served, and whether a real process or the supervisor's thread is
# first to run is the scheduler's (a debugger's slows the supervisor).
case "$mode" in
    exit*|signal) until [ -e "$d/looked.$$" ]; do :; done ;;
esac
case "$mode" in
    exit*) exit "${mode#exit }" ;;
    signal) kill -KILL $$ ;;
    hang) exec sleep 600 ;;
esac
"#;

impl World {
    fn new(plan: &[&str]) -> World {
        let root = fixtures::root();
        let dir = root.root().join("fake");
        fixtures::mkdirs(&dir);
        let server =
            fixture_program::install_program(&*fixtures::fs(), &dir.join("server"), SCRIPT)
                .expect("a fake server");
        fixtures::put_mode(dir.join("plan"), &plan.join("\n"), 0o644);
        let home = dir.join("home/.ctxloom");
        let files = DaemonFiles::new(fixtures::fs(), &home);
        World {
            _root: root,
            dir,
            server,
            files,
            misread: std::cell::RefCell::new(None),
            serving: std::cell::Cell::new(true),
        }
    }

    /// Mark the server `pid` as looked at, which lets a server that ends end.
    fn looked(&self, pid: u32) -> &World {
        fixtures::put_mode(self.dir.join(format!("looked.{pid}")), "", 0o644);
        self
    }

    fn starts(&self) -> u32 {
        fixtures::fs()
            .read_to_string(&self.dir.join("count"))
            .map(|n| n.trim().parse().expect("a count"))
            .unwrap_or(0)
    }

    fn run(&self, stop: &AtomicBool, raise_on_wait: bool) -> Result<Ended, Unsupervised> {
        self.run_with(stop, raise_on_wait, None, &|| {})
    }

    fn run_with(
        &self,
        stop: &AtomicBool,
        raise_on_wait: bool,
        lifeline: Option<&std::path::Path>,
        on_started: &dyn Fn(),
    ) -> Result<Ended, Unsupervised> {
        // The clock stands still: a real process takes real time to start
        // and to end, which a clock that ran on every look would read as a
        // server that never serves. The race here is the process's own.
        let wait = |_: Duration| {
            std::thread::yield_now();
            // Raised once the server has started (it wrote its count): the
            // stop meets a server that runs, never one not yet started.
            if fixtures::exists(self.dir.join("count")) {
                on_started();
                if raise_on_wait {
                    stop.store(true, Ordering::SeqCst);
                }
            }
        };
        let now = || Duration::ZERO;
        let look = |pid: u32| match self.looked(pid).serving.get() {
            true => Seen {
                health: Health::Ready,
                phase: Some(Phase::Serving),
            },
            false => Seen {
                health: Health::Down,
                phase: None,
            },
        };
        let configured = || match self.misread.borrow().clone() {
            Some(misread) => Err(misread),
            None => Ok(()),
        };
        supervise(
            &self.files,
            &Start {
                program: self.server.clone(),
                args: vec![self.dir.display().to_string()],
                stamp: STAMP.to_string(),
            },
            stop,
            &Time {
                wait: &wait,
                now: &now,
                wall: &|| WALL,
                look: &look,
                capture: &|_| Vec::new(),
                broker: None,
            },
            Duration::ZERO,
            lifeline,
            &configured,
        )
    }
}

/// Ruling 2, over real exits: a signal, a panic's 101 and exit 32 each end a real process, and each
/// is restarted; the fourth start exits 0 and supervision ends. The supervisor held its lock and
/// recorded its pid while the server ran, and let both go when it ended.
#[test]
fn real_crashes_are_restarted_and_a_clean_exit_ends_supervision() {
    let world = World::new(&["signal", "exit 101", "exit 32", "exit 0"]);
    let ended = world.run(&AtomicBool::new(false), false);
    assert_eq!(ended, Ok(Ended::Clean));
    assert_eq!(world.starts(), 4);
    let saw = fixtures::fs()
        .read_to_string(&world.dir.join("saw"))
        .expect("the server saw the pid");
    assert_eq!(
        saw.trim(),
        std::process::id().to_string(),
        "the supervisor's pid was recorded before its server started"
    );
    assert_eq!(world.files.supervisor(), None, "the pids are cleared");
    assert_eq!(world.files.server_pid(), None);
    assert!(
        world.files.take_supervision(Duration::ZERO).is_ok(),
        "the supervisor lock is let go"
    );
}

/// A real server that lost the lock to another (its refusal's exit code) ends supervision without a
/// restart.
#[test]
fn a_real_server_that_lost_the_lock_is_not_restarted() {
    let held = ctxloom_compose::LibError::DaemonInstanceHeld {
        lock: String::new(),
    };
    let code = cli_support::ExitClass::exit(&held).code(false);
    let world = World::new(&[&format!("exit {code}"), "exit 0"]);
    let ended = world.run(&AtomicBool::new(false), false);
    assert_eq!(ended, Ok(Ended::Held));
    assert_eq!(world.starts(), 1);
}

/// A stop asked while a real server runs asks it to stop (SIGTERM), reads its death as a stop, and
/// starts no other.
#[test]
fn a_stop_ends_a_real_server_and_is_no_crash() {
    let world = World::new(&["hang", "exit 0"]);
    let ended = world.run(&AtomicBool::new(false), true);
    assert_eq!(ended, Ok(Ended::Stopped));
    assert_eq!(world.starts(), 1);
}

/// Another supervisor holds the supervisor lock: this one begins nothing.
#[test]
fn a_lock_another_holds_is_no_supervision() {
    let world = World::new(&["exit 0"]);
    let _held = world.files.take_supervision(Duration::ZERO).expect("held");
    let ended = world.run(&AtomicBool::new(false), false);
    assert!(matches!(ended, Err(Unsupervised::Held { .. })), "{ended:?}");
    assert_eq!(world.starts(), 0);
}

/// The single-instance lock is the SERVER's, not the supervisor's: a server still holding it (one a
/// dead supervisor left serving) does not stop a supervisor beginning. Its own server is the one
/// that finds the lock held and declines, which ends supervision as another daemon's (see
/// `a_real_server_that_lost_the_lock_is_not_restarted`).
#[test]
fn a_supervisor_takes_no_single_instance_lock() {
    let world = World::new(&["exit 0"]);
    let _server = world.files.hold_instance(Duration::ZERO).expect("held");
    let ended = world.run(&AtomicBool::new(false), false);
    assert_eq!(ended, Ok(Ended::Clean));
    assert_eq!(world.starts(), 1, "its server was started");
}

/// A supervisor's lock is held for as long as it supervises, so a client finds a supervisor in
/// backoff (its server gone, the single-instance lock free).
#[test]
fn a_supervisor_in_backoff_is_still_found_by_its_lock() {
    let world = World::new(&["exit 32", "exit 0"]);
    let seen = std::cell::Cell::new(None);
    let stop = AtomicBool::new(false);
    let ended = world.run_with(&stop, false, None, &|| {
        // Looked at as the supervisor runs, with no server holding any lock:
        // the fake server never takes the single-instance lock.
        if seen.get().is_none() {
            seen.set(Some(world.files.supervisor()));
        }
    });
    assert_eq!(ended, Ok(Ended::Clean));
    assert_eq!(
        seen.get().flatten(),
        Some(std::process::id()),
        "found by the supervisor lock while the instance lock is free"
    );
}

/// SIGTERM, as the machine would raise it, raises the supervisor's stop flag.
#[test]
fn a_sigterm_raises_the_stop() {
    let (raise, signals) = os::Signals::fake(&[os::Signal::Terminate]);
    let flag = Arc::new(AtomicBool::new(false));
    raise.raise(os::Signal::Terminate);
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime")
        .block_on(hear_stop(signals, Arc::clone(&flag)));
    assert!(flag.load(Ordering::SeqCst));
}

/// The test that started a supervisor goes (its lifeline lock is let go): the supervisor ends its
/// server and itself, and starts no other. Forced, not waited for: the stop flag is never raised (a
/// safety that would is told apart).
#[test]
fn a_supervisor_ends_with_its_test_and_takes_its_server_along() {
    let world = World::new(&["hang", "exit 0"]);
    let lifeline_files = DaemonFiles::with_instance(
        fixtures::fs(),
        &world.dir.join("test-home"),
        world.dir.join("lifeline/daemon.lock"),
    );
    let lifeline = world.dir.join("lifeline/daemon.lock");
    let held = std::cell::RefCell::new(Some(
        lifeline_files
            .hold_instance(Duration::ZERO)
            .expect("the test's lifeline"),
    ));
    let stop = AtomicBool::new(false);
    let looks = std::cell::Cell::new(0_u32);
    let ended = world.run_with(&stop, false, Some(&lifeline), &|| {
        // The test goes: its lifeline is let go. A safety stop, were the
        // supervisor deaf to it, ends the run after a bounded number of looks.
        held.borrow_mut().take();
        looks.set(looks.get() + 1);
        if looks.get() > 200 {
            stop.store(true, Ordering::SeqCst);
        }
    });
    assert_eq!(ended, Ok(Ended::Stopped));
    assert!(
        !stop.load(Ordering::SeqCst),
        "the supervisor ended with its test, not by the safety stop"
    );
    assert_eq!(
        world.starts(),
        1,
        "no server was started after the test went"
    );
    let pid: u32 = fixtures::fs()
        .read_to_string(&world.dir.join("pid"))
        .expect("the server's pid")
        .trim()
        .parse()
        .expect("a pid");
    assert!(super::super::pid::exited(pid), "its server is gone");
}

/// A home config that does not read ends a real supervision with no server started, and the lock
/// and the pids are let go as they are at any end.
#[test]
fn a_misread_home_config_starts_no_real_server() {
    let world = World::new(&["exit 0"]);
    let misread = Misread(coded_diagnostic::Report::new(
        "library-application-config-unparsable",
    ));
    *world.misread.borrow_mut() = Some(misread.clone());
    let ended = world.run(&AtomicBool::new(false), false);
    assert_eq!(ended, Ok(Ended::Misconfigured(misread)));
    assert_eq!(world.starts(), 0);
    assert_eq!(world.files.supervisor(), None, "the pids are cleared");
    assert!(
        world.files.take_supervision(Duration::ZERO).is_ok(),
        "the supervisor lock is let go"
    );
}

/// The lock comes first: with another supervisor holding it, a config that does not read is not
/// this one's to report (the holder is waited for).
#[test]
fn a_held_lock_is_told_before_a_misread_config() {
    let world = World::new(&["exit 0"]);
    *world.misread.borrow_mut() = Some(Misread(coded_diagnostic::Report::new("x")));
    let _held = world.files.take_supervision(Duration::ZERO).expect("held");
    let ended = world.run(&AtomicBool::new(false), false);
    assert!(matches!(ended, Err(Unsupervised::Held { .. })), "{ended:?}");
}

/// A first server that ends before it was ever seen serving is not started again: the supervision
/// ends, saying why (the second start would be the same start). Here a real exit 32 from a real
/// process that never answered.
#[test]
fn a_real_first_server_that_never_served_is_not_restarted() {
    let world = World::new(&["exit 32", "exit 0"]);
    world.serving.set(false);
    let ended = world.run(&AtomicBool::new(false), false);
    assert!(matches!(ended, Ok(Ended::NeverServed(_))), "{ended:?}");
    assert_eq!(world.starts(), 1);
}

/// Giving up is remembered: a crash loop leaves a record naming this build, when, and the reason
/// the supervisor gave, 0600, for the clients that would start it again.
#[test]
fn a_crash_loop_leaves_a_give_up_record_of_this_build() {
    let world = World::new(&["exit 32"; 8]);
    let ended = world.run(&AtomicBool::new(false), false);
    let Ok(Ended::CrashLoop(why)) = ended else {
        panic!("{ended:?}");
    };
    let record = world.files.give_up().expect("the give-up was recorded");
    assert_eq!(record.stamp, STAMP);
    assert_eq!(record.at_unix_seconds, WALL);
    assert_eq!(record.why, why, "the reason is the one the supervisor gave");
    let path = world
        .dir
        .join("home/.ctxloom/daemon")
        .join(ctxloom_compose::daemon::files::GIVE_UP_FILE);
    if os::host().flavor() == os::Flavor::Unix {
        let mode = fixtures::fs().metadata(&path).unwrap().mode.unwrap();
        assert_eq!(mode.bits(), 0o600);
    }
}

/// A first server that never served is not remembered: it is the next client's to start again (one
/// death at the start is no loop), so the scenarios of a daemon killed at its start converge on the
/// retry.
#[test]
fn a_first_server_that_never_served_leaves_no_give_up_record() {
    let world = World::new(&["exit 32", "exit 0"]);
    world.serving.set(false);
    let ended = world.run(&AtomicBool::new(false), false);
    assert!(matches!(ended, Ok(Ended::NeverServed(_))), "{ended:?}");
    assert_eq!(world.files.give_up(), None);
}

/// Only a give-up is remembered: a clean end and a stop leave no record, so the next client starts
/// the daemon as usual.
#[test]
fn an_end_that_is_no_give_up_leaves_no_record() {
    let world = World::new(&["exit 0"]);
    assert_eq!(world.run(&AtomicBool::new(false), false), Ok(Ended::Clean));
    assert_eq!(world.files.give_up(), None);
    let world = World::new(&["hang", "exit 0"]);
    assert_eq!(world.run(&AtomicBool::new(false), true), Ok(Ended::Stopped));
    assert_eq!(world.files.give_up(), None);
}

/// A loaded machine (load near 30) can take longer than the one second a client allows a health
/// check; the supervisor asks with a bound of its own, for a slow answer is not a Down, and a Down
/// is a kill. A discovery of another process's is no answer, and nothing is asked.
#[test]
fn the_supervisor_asks_a_servers_health_within_its_own_longer_bound() {
    use super::seen_by;
    use ctxloom_compose::daemon::{HEALTH_WAIT, SUPERVISED_HEALTH_WAIT};
    let world = World::new(&[]);
    let discovery = run_ports::Discovery {
        stamp: STAMP.to_string(),
        pid: 4242,
        endpoint: "https://127.0.0.1:1".to_string(),
        cert: run_ports::PublicCert::from_der(vec![0x30, 0x00]).unwrap(),
        bearer: run_ports::Token::from_bytes([7; 32]),
        home: "/home/u".to_string(),
    };
    world.files.publish(&discovery).expect("published");
    let asked = std::cell::RefCell::new(Vec::new());
    let ask = |_: &run_ports::Discovery, within: Duration| {
        asked.borrow_mut().push(within);
        Health::Down
    };
    let seen = seen_by(&world.files, 4242, &ask);
    assert_eq!(seen.health, Health::Down);
    assert_eq!(*asked.borrow(), vec![SUPERVISED_HEALTH_WAIT]);
    assert!(SUPERVISED_HEALTH_WAIT >= Duration::from_secs(5));
    assert!(SUPERVISED_HEALTH_WAIT > HEALTH_WAIT);
    // A discovery of another process's is no answer, and nothing is asked.
    seen_by(&world.files, 1, &ask);
    assert_eq!(asked.borrow().len(), 1);
}

/// The longer check must not let the check itself outlast the grace: one check fits in the grace it
/// feeds.
#[test]
fn a_health_check_is_no_longer_than_the_grace() {
    assert!(
        ctxloom_compose::daemon::SUPERVISED_HEALTH_WAIT <= super::supervise::GRACE,
        "one check must fit in the grace it feeds"
    );
}
