//! The clock is moved by the moments that the program says, and by nothing it has not said yet. Between the end of a run and the
//! program saying when it starts again the lists may disagree (a run's end and the restart that follows it are two rows written one
//! after the other): a list that shows every run ended and no start due is not the program saying that none is. WORKER-LOST's
//! "A child that crashes again and again is tried after growing waits" was red once with a last wait of 2,744,000 ms for a limit of
//! 180,000 ms: the rest of the time had been passed in one jump between the two writes.

#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: it writes a program of its own"
)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command};
use std::time::Duration;

use common::{start, world_with};
use next_acceptance::stand_in::AgentDir;
use serde_json::json;
use worker_ports::{At, Clock};
use worker_test_support::SharedClock;

const WORKER: &str = "brisk-copper-moth";

/// A process of the test home, so that something runs there; ended with the test, also when it fails.
struct Running(Child);

impl Running {
    fn in_home(test: &Path) -> Running {
        Running(
            Command::new("sleep")
                .arg("300")
                .env(worker_test_support::TEST_HOME_VARIABLE, test)
                .spawn()
                .expect("sleep"),
        )
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn list_of(kind: &str, at: Option<u64>) -> String {
    json!([{"name": WORKER, "role": "developer", "state": kind, "state_kind": kind, "at": at, "tries": 1}])
        .to_string()
}

fn show_of(runs: usize) -> String {
    let runs: Vec<_> = (1..=runs)
        .map(|n| json!({"number": n, "since": "00:00", "until": "00:01", "how": "exited (code 1)"}))
        .collect();
    json!({"name": WORKER, "state_kind": "idle", "runs": runs}).to_string()
}

/// Sleeps on the shared clock until `at`, in a thread of its own; the sleeper is on the clock when this returns. Gives the time at
/// which it woke.
fn sleeper(clock: &SharedClock, at: At) -> std::thread::JoinHandle<At> {
    let clock: &'static SharedClock = Box::leak(Box::new(clock.clone()));
    let asleep = clock.sleep_until(at);
    std::thread::spawn(move || {
        futures::executor::block_on(asleep);
        clock.now()
    })
}

#[test]
fn the_rest_of_the_time_is_not_passed_while_the_lists_are_between_a_crash_and_its_restart() {
    let mut world = world_with(WORKER, &[(7, start(0))]);
    let _running = Running::in_home(&world.d.test);
    let clock = world.d.clock.clone();
    let first = clock.now();
    let (again, last) = (
        first.checked_add(Duration::from_secs(5)).unwrap(),
        first.checked_add(Duration::from_secs(15)).unwrap(),
    );
    let total = Duration::from_secs(100);
    let end = first.checked_add(total).unwrap();
    let dir = world.d.bin.join("lists");
    std::fs::create_dir_all(&dir).expect("folder");
    let write = |name: &str, text: String| std::fs::write(dir.join(name), text).expect("file");
    // What the lists say: a restart at +5; then twice a worker that has no run and no start due (the end is written, the restart is
    // not yet); then the restart at +15, and after the third start, no more.
    write(
        "list.1",
        list_of("starts-again", Some(again.since_epoch().as_secs())),
    );
    write("list.2", list_of("idle", None));
    write("list.3", list_of("idle", None));
    write(
        "list.rest",
        list_of("starts-again", Some(last.since_epoch().as_secs())),
    );
    write("show.stale", show_of(2));
    let script = format!(
        "#!/bin/sh\nD='{d}'\ncase \"$*\" in\n\"worker list --format json\") n=$(cat \"$D/count\" 2>/dev/null || echo 0); n=$((n+1)); echo $n > \"$D/count\"; f=\"$D/list.$n\"; [ -f \"$f\" ] || f=\"$D/list.rest\"; cat \"$f\";;\n\"worker show {w} --format json\") if [ -f \"$D/show.final\" ]; then cat \"$D/show.final\"; else cat \"$D/show.stale\"; fi;;\n*) exit 0;;\nesac\n",
        d = dir.display(),
        w = WORKER
    );
    let path = world.d.bin.join("ctxloom-next");
    std::fs::write(&path, script).expect("the fake program");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("exec");
    world.d.set_program(path);
    // The program's two alarms, and what the agent does when each comes: it starts again.
    let agent = AgentDir::of(&world.d.test, WORKER);
    let (first_alarm, second_alarm) = (sleeper(&clock, again), sleeper(&clock, last));
    let (a, b) = (agent.clone(), agent);
    let (c2, dir3) = (clock.clone(), dir.clone());
    let helper = std::thread::spawn(move || {
        let woke = first_alarm.join().expect("alarm");
        a.event(
            8,
            json!({"ev": "start", "at": woke.since_epoch().as_secs()}),
        );
        woke
    });
    let helper2 = std::thread::spawn(move || {
        let woke = second_alarm.join().expect("alarm");
        // The third run ends at once; the program gives the worker up at the end of its time and has nothing else due.
        let give_up = sleeper(&c2, end.checked_add(Duration::from_secs(1)).unwrap());
        std::fs::write(dir3.join("list.rest"), list_of("idle", None)).expect("file");
        std::fs::write(dir3.join("show.final"), show_of(3)).expect("file");
        b.event(
            9,
            json!({"ev": "start", "at": woke.since_epoch().as_secs()}),
        );
        (woke, give_up)
    });
    world.pass_each_wait(WORKER, total).expect("the waits pass");
    helper.join().expect("first");
    let (woke, _give_up) = helper2.join().expect("second");
    assert_eq!(
        woke.since_epoch().as_secs(),
        last.since_epoch().as_secs(),
        "the clock was moved past the moment that the program said, to {} seconds after the first",
        woke.since_epoch().as_secs() - first.since_epoch().as_secs()
    );
    assert_eq!(world.d.clock.now(), end);
}
