//! Ending a stalled daemon: the grace is driven on a clock of the test's
//! own, and the process it kills is a real child the test spawned.

use std::cell::{Cell, RefCell};
use std::process::{Child, Command};
use std::time::Duration;

use super::{end, Ended, Means, GRACE, LOOK_EVERY};

/// A real process that never answers anything: the stalled "daemon".
fn stalled_process() -> Child {
    Command::new("sleep")
        .arg("600")
        .spawn()
        .expect("`sleep` starts")
}

/// A test's world: a virtual clock, the process, and what was done to it.
struct World {
    child: RefCell<Child>,
    /// Time passed on the test's clock.
    passed: Cell<Duration>,
    /// Whether the kill was sent.
    killed: Cell<bool>,
    /// How many looks at the daemon answered "stalled" before it recovers.
    stalled_for: Cell<Option<u32>>,
}

impl World {
    fn new() -> World {
        World {
            child: RefCell::new(stalled_process()),
            passed: Cell::new(Duration::ZERO),
            killed: Cell::new(false),
            stalled_for: Cell::new(None),
        }
    }

    fn pid(&self) -> u32 {
        self.child.borrow().id()
    }

    fn exited(&self) -> bool {
        matches!(self.child.borrow_mut().try_wait(), Ok(Some(_)))
    }

    /// `end` over this world, killing the real process unless `kill_fails`.
    fn ended(&self, kill_fails: bool) -> Ended {
        let stalled = || match self.stalled_for.get() {
            None => true,
            Some(0) => false,
            Some(left) => {
                self.stalled_for.set(Some(left - 1));
                true
            }
        };
        let wait = |span: Duration| {
            self.passed.set(self.passed.get() + span);
            // Once killed, the process's exit is awaited here, so what the
            // next look finds is forced and no real time is guessed at.
            if self.killed.get() {
                let _ = self.child.borrow_mut().wait();
            }
        };
        let kill = |pid: u32| {
            if kill_fails {
                return Err("not permitted".to_string());
            }
            self.killed.set(true);
            let sent = Command::new("kill")
                .args(["-KILL", &pid.to_string()])
                .status()
                .map_err(|e| e.to_string())?;
            sent.success()
                .then_some(())
                .ok_or("kill failed".to_string())
        };
        let gone = |_| self.exited();
        end(
            self.pid(),
            GRACE,
            &Means {
                stalled: &stalled,
                wait: &wait,
                kill: &kill,
                gone: &gone,
            },
        )
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = self.child.borrow_mut().kill();
        let _ = self.child.borrow_mut().wait();
    }
}

/// A daemon that stays silent for the whole grace has its pid killed, and the process is gone when
/// `end` says so; the grace passes on the test's clock, never in real time (owner ruling D14c,
/// stuck-boil).
#[test]
fn a_daemon_silent_for_the_whole_grace_is_killed() {
    let world = World::new();
    assert_eq!(world.ended(false), Ended::Killed);
    assert!(world.killed.get(), "its pid was killed");
    assert!(world.exited(), "its process is gone");
    assert!(
        world.passed.get() >= GRACE,
        "the grace was waited out first"
    );
}

/// The kill waits for the grace: a daemon looked at before it elapsed is not killed, so one slow to
/// answer is not ended for being slow.
#[test]
fn the_pid_is_not_killed_before_the_grace_has_passed() {
    let world = World::new();
    world.stalled_for.set(Some(2));
    assert_eq!(world.ended(false), Ended::Recovered);
    assert!(!world.killed.get());
    assert!(!world.exited(), "the process still runs");
    assert!(world.passed.get() < GRACE);
}

/// A daemon that answers again within the grace is asked to stop as any daemon, not killed, because
/// it may host runs.
#[test]
fn a_daemon_that_answers_again_is_recovered_and_left_running() {
    let world = World::new();
    world.stalled_for.set(Some(0));
    assert_eq!(world.ended(false), Ended::Recovered);
    assert!(!world.killed.get());
    assert_eq!(
        world.passed.get(),
        Duration::ZERO,
        "looked at before waiting"
    );
}

/// A kill that fails is a survivor, never reported as killed.
#[test]
fn a_kill_that_fails_is_a_survivor() {
    let world = World::new();
    assert_eq!(world.ended(true), Ended::Survived);
    assert!(!world.exited());
}

/// A process still there a grace after the kill is a survivor too.
#[test]
fn a_process_that_outlives_the_kill_is_a_survivor() {
    let world = World::new();
    let pid = world.pid();
    let stalled = || true;
    let wait = |_| {};
    let kill = |_| Ok(());
    let gone = |_| false;
    let ended = end(
        pid,
        GRACE,
        &Means {
            stalled: &stalled,
            wait: &wait,
            kill: &kill,
            gone: &gone,
        },
    );
    assert_eq!(ended, Ended::Survived);
}

/// The look interval divides the grace, so the clock reaches it exactly.
#[test]
fn the_grace_is_a_whole_number_of_looks() {
    assert_eq!(GRACE.as_millis() % LOOK_EVERY.as_millis(), 0);
}
