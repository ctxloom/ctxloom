//! The program under a test home: with the `test-support` feature and the home named in the environment, it runs on the clock
//! that every process of the home shares and reaches named moments that a scenario holds. Without the feature none of this is
//! in the program (`tests/daemon.rs` proves it on the built program), so this file is the feature's.
#![cfg(feature = "test-support")]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use file_system::{Fs, Open};
use seat_test_support::{SharedClock, TestMoments, TEST_HOME_VARIABLE};
use test_dir::TestDir;

const PROGRAM: &str = env!("CARGO_BIN_EXE_ctxloom-next");

fn fs() -> Arc<dyn Fs> {
    Arc::new(file_system::Os::new(os::host(), Path::new("/")).unwrap())
}

/// A nats-server as far as the supervisor can tell, that ends at once when it is started.
fn short_lived_nats(dir: &Path) -> PathBuf {
    let body =
        "if [ \"$1\" = \"--version\" ]; then echo 'nats-server: v2.14.10'; exit 0; fi\nexit 1\n";
    fixture_program::install_program(fs().as_ref(), &dir.join("nats-server"), body).unwrap()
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

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(PROGRAM);
        command
            .args(args)
            .arg("--data")
            .arg(self.data())
            .env(TEST_HOME_VARIABLE, self.test_home())
            .env_remove("CTXLOOM_DATA_DIR")
            .stdin(Stdio::null());
        command
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = self.command(&["daemon", "stop"]).output();
        for name in ["daemon", "bus", "supervisor"] {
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

/// The supervisor runs on the clock of the test home: a program that ended is started again at a time of that clock, which
/// starts on 2027-01-01 and stands still, and not at a time of the machine's.
#[test]
fn the_supervisor_waits_on_the_clock_of_the_test_home() {
    let world = World::new("test-home-clock");
    let nats = short_lived_nats(world.dir.path());
    let clock = SharedClock::open(&world.test_home()).unwrap();
    let log = world.dir.path().join("supervisor.out");
    let out = fs().open(&log, Open::Append(os::Mode::FILE)).unwrap();
    let mut supervisor = world
        .command(&["supervise", "--first-wait-ms", "5000"])
        .arg("--nats-server")
        .arg(&nats)
        .stdout(Stdio::null())
        .stderr(out)
        .spawn()
        .unwrap();
    // The bus ended at once and waits for the clock to reach the time it is to be started again: nothing moves it.
    clock.wait_for_sleepers(1).unwrap();
    let said = fs().read_to_string(&log).unwrap();
    // 2027-01-01T00:00:00Z is 1798761600; the first wait is five seconds.
    assert!(
        said.contains("bus: ended, started again at 1798761605s"),
        "{said}"
    );
    supervisor.kill().unwrap();
    supervisor.wait().unwrap();
}

/// A scenario that holds the daemon at the moment it is bound keeps it from serving: the command that started it waits, the
/// status says it does not serve, and once the moment is let go the command returns with the daemon serving.
#[test]
fn a_daemon_held_at_a_moment_does_not_serve_until_it_is_let_go() {
    let world = World::new("test-home-moment");
    let nats = short_lived_nats(world.dir.path());
    let moments = TestMoments::open(&world.test_home()).unwrap();
    moments.hold("daemon-starting").unwrap();
    let start = world
        .command(&["daemon", "start", "--wait-s", "120"])
        .arg("--nats-server")
        .arg(&nats)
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
