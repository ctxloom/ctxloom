use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::time::Duration;

use test_dir::TestDir;

use super::{SharedClock, TestMoments};
use worker_ports::{At, Clock, Moment, Moments};

const HOME: &str = "WORKER_PORTS_SEAM_HOME";
const JOB: &str = "WORKER_PORTS_SEAM_JOB";

/// The other process of these tests: the test binary run again on the one test below, which does what `JOB` says.
/// Run on its own, with no job, it does nothing.
#[test]
#[ignore = "the second process of the seam's tests, not a test"]
fn the_seam_child_process() {
    let (Ok(home), Ok(job)) = (std::env::var(HOME), std::env::var(JOB)) else {
        return;
    };
    let home = PathBuf::from(home);
    match job.split_once(':') {
        Some(("sleep", until)) => {
            let clock = SharedClock::open(&home).unwrap();
            let until = At::from_unix(Duration::from_secs(until.parse().unwrap()));
            futures::executor::block_on(clock.sleep_until(until));
            std::fs::write(
                home.join("woke"),
                clock.now().since_epoch().as_secs().to_string(),
            )
            .unwrap();
        }
        Some(("moment", name)) => {
            let moments = TestMoments::open(&home).unwrap();
            // Every moment of these tests is named by the scenario, so the name is leaked to be `'static`.
            let name: &'static str = Box::leak(name.to_owned().into_boxed_str());
            moments.reached(Moment::new(name));
            std::fs::write(home.join(format!("passed-{}", std::process::id())), "").unwrap();
        }
        _ => panic!("no such job: {job}"),
    }
}

/// A started process, ended with the test whatever happens to it.
struct Started(Child);

impl Drop for Started {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Started {
    fn finish(mut self) -> ExitStatus {
        self.0.wait().unwrap()
    }
}

fn start(home: &Path, job: &str) -> Started {
    // The test's own path, taken from the compiler: a name written out would match nothing after a move, and the parent
    // would wait for a child that did nothing.
    let (_, module) = module_path!().split_once("::").unwrap();
    let test = format!("{module}::the_seam_child_process");
    let child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            &test,
            "--nocapture",
            "--test-threads=1",
        ])
        .env(HOME, home)
        .env(JOB, job)
        .spawn()
        .unwrap();
    Started(child)
}

fn passed(home: &Path) -> usize {
    std::fs::read_dir(home)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("passed-")
        })
        .count()
}

/// A clock moved in this process wakes a sleeper in another, and the sleeper wakes at the moved time, not before.
#[test]
fn a_clock_moved_here_wakes_a_sleeper_in_another_process() {
    let home = TestDir::new("seam-clock");
    let clock = SharedClock::open(home.path()).unwrap();
    let until = clock.now().checked_add(Duration::from_secs(60)).unwrap();
    let sleeper = start(
        home.path(),
        &format!("sleep:{}", until.since_epoch().as_secs()),
    );
    clock.wait_for_sleepers(1).unwrap();
    clock.advance(Duration::from_secs(59)).unwrap();
    clock.advance(Duration::from_secs(1)).unwrap();
    assert!(sleeper.finish().success());
    let woke: u64 = std::fs::read_to_string(home.path().join("woke"))
        .unwrap()
        .parse()
        .unwrap();
    assert!(woke >= until.since_epoch().as_secs(), "{woke}");
}

/// The clock is one for every process of the home: what one sets, another reads, and it never moves of itself.
#[test]
fn the_clock_is_shared_and_stands_still() {
    let home = TestDir::new("seam-clock-shared");
    let one = SharedClock::open(home.path()).unwrap();
    let other = SharedClock::open(home.path()).unwrap();
    let before = one.now();
    assert_eq!(other.now(), before);
    let moved = one.advance(Duration::from_secs(3600)).unwrap();
    assert_eq!(other.now(), moved);
    assert_eq!(
        moved,
        before.checked_add(Duration::from_secs(3600)).unwrap()
    );
    // A time that has come needs no wait.
    futures::executor::block_on(other.sleep_until(before));
}

/// A process is killed where the scenario said, and only the first to get there.
#[test]
fn a_process_is_killed_at_a_named_moment_the_first_to_reach_it() {
    let home = TestDir::new("seam-kill");
    let moments = TestMoments::open(home.path()).unwrap();
    moments.kill("after-record").unwrap();
    let first = start(home.path(), "moment:after-record").finish();
    assert_eq!(first.signal(), Some(libc::SIGKILL));
    assert_eq!(passed(home.path()), 0);
    let second = start(home.path(), "moment:after-record").finish();
    assert!(second.success());
    assert_eq!(passed(home.path()), 1);
}

/// Two processes held at one moment are let go together, by one release, and a process that comes later is not held.
#[test]
fn two_processes_held_at_one_moment_are_let_go_together() {
    let home = TestDir::new("seam-hold");
    let moments = TestMoments::open(home.path()).unwrap();
    moments.hold("handing").unwrap();
    let a = start(home.path(), "moment:handing");
    let b = start(home.path(), "moment:handing");
    moments.wait_held("handing", 2).unwrap();
    assert_eq!(passed(home.path()), 0);
    assert_eq!(moments.release("handing").unwrap(), 2);
    assert!(a.finish().success());
    assert!(b.finish().success());
    assert_eq!(passed(home.path()), 2);
    assert!(start(home.path(), "moment:handing").finish().success());
}

/// A moment nobody holds or kills is passed through.
#[test]
fn a_moment_nobody_named_is_passed() {
    let home = TestDir::new("seam-free");
    let moments = TestMoments::open(home.path()).unwrap();
    moments.reached(Moment::new("anywhere"));
}
