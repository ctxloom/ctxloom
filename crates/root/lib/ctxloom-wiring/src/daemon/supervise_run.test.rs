//! The supervisor over real processes: a fake server script, started for
//! real, that ends as a plan says; the clock is the test's own and stands
//! still, so no backoff is waited out. What the machine does (a signal
//! killing a process, an exit status) is real.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use ctxloom_compose::daemon::files::DaemonFiles;
use ctxloom_compose::fixtures;

use super::super::supervise::Ended;
use super::{hear_stop, supervise, Start, Time, Unsupervised};

/// A world: a home, its daemon files, and a fake server script whose Nth
/// start does what line N of its plan says.
struct World {
    _root: file_system::Rooted,
    dir: std::path::PathBuf,
    server: std::path::PathBuf,
    files: DaemonFiles,
}

const SCRIPT: &str = r#"#!/bin/sh
d=$1
echo $$ > "$d/pid"
n=$(cat "$d/count" 2>/dev/null || echo 0)
n=$((n+1))
echo "$n" > "$d/count"
cat "$d/home/.ctxloom/daemon/supervisor.pid" > "$d/saw" 2>/dev/null
mode=$(sed -n "${n}p" "$d/plan")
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
        }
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
        supervise(
            &self.files,
            &Start {
                program: self.server.clone(),
                args: vec![self.dir.display().to_string()],
            },
            stop,
            &Time {
                wait: &wait,
                now: &now,
            },
            Duration::ZERO,
            lifeline,
        )
    }
}

// Ruling 2, over real exits: a signal, a panic's 101 and exit 32 each end a
// real process, and each is restarted; the fourth start exits 0 and
// supervision ends. The supervisor held the lock and recorded its pid
// while the server ran, and let both go when it ended.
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
        world.files.hold_instance(Duration::ZERO).is_some(),
        "the lock is let go"
    );
}

// A server that lost the lock to another (its refusal's exit code) ends
// supervision without a restart.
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

// A stop asked while a real server runs asks it to stop (SIGTERM), reads its
// death as a stop, and starts no other.
#[test]
fn a_stop_ends_a_real_server_and_is_no_crash() {
    let world = World::new(&["hang", "exit 0"]);
    let ended = world.run(&AtomicBool::new(false), true);
    assert_eq!(ended, Ok(Ended::Stopped));
    assert_eq!(world.starts(), 1);
}

// Another supervisor holds the lock: this one begins nothing.
#[test]
fn a_lock_another_holds_is_no_supervision() {
    let world = World::new(&["exit 0"]);
    let _held = world.files.hold_instance(Duration::ZERO).expect("held");
    let ended = world.run(&AtomicBool::new(false), false);
    assert!(matches!(ended, Err(Unsupervised::Held { .. })), "{ended:?}");
    assert_eq!(world.starts(), 0);
}

// SIGTERM, as the machine would raise it, raises the stop.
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

// The test that started a supervisor goes (its lifeline lock is let go): the
// supervisor ends its server and itself, and starts no other. Forced, not
// waited for: the test lets the lifeline go once the server runs, and the
// stop flag is never raised (a safety that would is told apart below).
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
