//! The clock is moved to the moment that the program says it tries again, and not to the first moment that something sleeps for.
//! When a child has met its usage limit with no time named, the list says "usage limit" from the end of the run, and the time of the
//! next try from the restart that follows it: until then other sleepers may be the only ones on the clock. RUN-LIMIT-001 was red once
//! with waits of [65, 10, 20] seconds for [5, 10, 20]: the clock went to a sleeper a minute away, and the program that had not yet
//! said when it tries again took its wait from there.

#![allow(
    clippy::disallowed_methods,
    reason = "a test crate: it writes a program of its own"
)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use common::{sleeper, start, world_with, Running};
use next_acceptance::sentences::dispatch;
use next_acceptance::stand_in::AgentDir;
use serde_json::json;
use worker_ports::Clock;

const WORKER: &str = "brisk-copper-moth";

fn limit(until: Option<u64>) -> String {
    json!([{"name": WORKER, "role": "developer", "state": "usage limit", "state_kind": "usage-limit", "until": until.map(next_acceptance::said::rfc3339_text)}]).to_string()
}

#[test]
fn the_clock_goes_to_the_moment_the_program_says_and_not_to_the_first_sleeper() {
    let mut world = world_with(WORKER, &[(7, start(0))]);
    let _running = Running::in_home(&world.d.test);
    let clock = world.d.clock.clone();
    let first = clock.now();
    let at = move |secs| first.checked_add(Duration::from_secs(secs)).unwrap();
    let dir = world.d.bin.join("lists");
    std::fs::create_dir_all(&dir).expect("folder");
    let fifo = dir.join("said");
    assert!(std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("mkfifo")
        .success());
    // The list says no time at its first look, and the time of the next try at the second; the second look is what lets the
    // program's alarm be set (the late alarm that the daemon sets once the restart is recorded).
    std::fs::write(dir.join("list.1"), limit(None)).expect("file");
    std::fs::write(
        dir.join("list.rest"),
        limit(Some(at(5).since_epoch().as_secs())),
    )
    .expect("file");
    let script = format!(
        "#!/bin/sh\nD='{d}'\ncase \"$*\" in\n\"worker list --format json\") n=$(cat \"$D/count\" 2>/dev/null || echo 0); n=$((n+1)); echo $n > \"$D/count\"; f=\"$D/list.$n\"; [ -f \"$f\" ] || {{ f=\"$D/list.rest\"; [ -f \"$D/fired\" ] || {{ touch \"$D/fired\"; echo go > \"$D/said\"; }}; }}; cat \"$f\";;\n*) exit 0;;\nesac\n",
        d = dir.display()
    );
    let path = world.d.bin.join("ctxloom-next");
    std::fs::write(&path, script).expect("the fake program");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("exec");
    world.d.set_program(path);
    let agent = AgentDir::of(&world.d.test, WORKER);
    let starts_again = move |agent: AgentDir, pid: u32, woke: std::time::Duration| {
        agent.event(pid, json!({"ev": "start", "at": woke.as_secs()}));
        agent.event(pid, json!({"ev": "limit-reached"}));
    };
    // Something else sleeps a minute away, and is on the clock from the start.
    let distraction = sleeper(&clock, at(60));
    let (a, b) = (agent.clone(), agent);
    let (c1, c2) = (clock.clone(), clock.clone());
    let late = std::thread::spawn(move || {
        // The program's own alarm is set when the list says its time: the list's look at it is what is waited for.
        let hear = std::fs::read(&fifo).expect("the list said when");
        assert!(!hear.is_empty());
        let alarm = sleeper(&c1, at(5));
        let woke = alarm.join().expect("alarm");
        starts_again(a, 8, woke.since_epoch());
    });
    let after_the_jump = std::thread::spawn(move || {
        // What the program does when the clock is moved a minute: it sets its alarm five seconds on.
        let woke = distraction.join().expect("distraction");
        let alarm = sleeper(&c2, woke.checked_add(Duration::from_secs(5)).unwrap());
        let woke = alarm.join().expect("alarm");
        starts_again(b, 9, woke.since_epoch());
    });
    dispatch(
        &mut world,
        &format!(
            r#"the clock passes each wait in turn until "{WORKER}" has met the limit 1 more times"#
        ),
    )
    .expect("the wait passes");
    assert_eq!(world.limit_waits, [5], "the wait was not the program's own");
    late.join().expect("late");
    drop(after_the_jump);
}
